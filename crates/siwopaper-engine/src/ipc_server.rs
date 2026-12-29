use siwopaper_core::{Command, Response, PIPE_NAME};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{FlushFileBuffers, ReadFile, WriteFile, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub struct IpcRequest {
    pub command: Command,
    pub reply: mpsc::SyncSender<Response>,
}

pub struct IpcServer {
    rx: mpsc::Receiver<IpcRequest>,
    stop: Arc<AtomicBool>,
}

impl IpcServer {
    pub fn start(hwnd: HWND, wake_msg: u32) -> Self {
        let (tx, rx) = mpsc::channel::<IpcRequest>();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let hwnd_raw = hwnd.0 as isize;

        thread::Builder::new()
            .name("siwopaper-ipc".to_string())
            .spawn(move || {
                let pipe_name_w: Vec<u16> = PIPE_NAME
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();

                while !stop_bg.load(Ordering::Acquire) {
                    let pipe = unsafe {
                        CreateNamedPipeW(
                            PCWSTR(pipe_name_w.as_ptr()),
                            PIPE_ACCESS_DUPLEX,
                            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                            PIPE_UNLIMITED_INSTANCES,
                            8192,
                            8192,
                            0,
                            None,
                        )
                    };

                    if pipe.is_invalid() {
                        thread::sleep(Duration::from_millis(250));
                        continue;
                    }

                    let connected = unsafe {
                        match ConnectNamedPipe(pipe, None) {
                            Ok(()) => true,
                            Err(e) => e.code() == ERROR_PIPE_CONNECTED.to_hresult(),
                        }
                    };

                    if !connected || stop_bg.load(Ordering::Acquire) {
                        unsafe {
                            let _ = CloseHandle(pipe);
                        }
                        continue;
                    }

                    handle_client(pipe, &tx, hwnd_raw, wake_msg);

                    unsafe {
                        let _ = FlushFileBuffers(pipe);
                        let _ = DisconnectNamedPipe(pipe);
                        let _ = CloseHandle(pipe);
                    }
                }
            })
            .expect("No se pudo iniciar el hilo IPC");

        Self { rx, stop }
    }

    pub fn try_recv(&self) -> Option<IpcRequest> {
        self.rx.try_recv().ok()
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

fn handle_client(
    pipe: HANDLE,
    tx: &mpsc::Sender<IpcRequest>,
    hwnd_raw: isize,
    wake_msg: u32,
) {
    let mut raw = Vec::with_capacity(512);
    let mut chunk = [0u8; 512];
    loop {
        let mut read = 0u32;
        let ok = unsafe { ReadFile(pipe, Some(&mut chunk), Some(&mut read), None).is_ok() };
        if !ok || read == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..read as usize]);
        if raw.contains(&b'\n') || raw.len() > 16384 {
            break;
        }
    }

    let line = String::from_utf8_lossy(&raw);
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return;
    }

    let response = match serde_json::from_str::<Command>(trimmed) {
        Ok(command) => {
            let (reply_tx, reply_rx) = mpsc::sync_channel::<Response>(1);
            if tx.send(IpcRequest { command, reply: reply_tx }).is_ok() {
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(hwnd_raw as *mut _)),
                        wake_msg,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
                reply_rx
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap_or_else(|_| Response::Error {
                        message: "Tiempo de espera agotado procesando comando".to_string(),
                    })
            } else {
                Response::Error {
                    message: "Motor desconectado".to_string(),
                }
            }
        }
        Err(e) => Response::Error {
            message: format!("Comando JSON invalido: {e}"),
        },
    };

    if let Ok(mut out) = serde_json::to_string(&response) {
        out.push('\n');
        let mut written = 0u32;
        unsafe {
            let _ = WriteFile(pipe, Some(out.as_bytes()), Some(&mut written), None);
        }
    }
}
