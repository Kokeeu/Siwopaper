cbuffer FrameUniforms : register(b0) {
    float2 u_resolution;
    float  u_time;
    float  u_aspect;
    float2 u_mouse;
    float2 u_pad;
};

struct PSInput {
    float4 position : SV_POSITION;
    float2 uv       : TEXCOORD0;
};

float4 ps_main(PSInput input) : SV_TARGET {
    float2 uv = input.uv;
    float2 p = float2((uv.x - 0.5) * u_aspect, 0.5 - uv.y);
    float2 tilt = (u_mouse - 0.5) * 0.08;

    float horizon = 0.06 + tilt.y;
    float3 col = lerp(float3(0.015, 0.020, 0.045), float3(0.055, 0.030, 0.115), saturate(uv.y * 1.4));

    // Horizon glow & soft synth sun
    float2 sunPos = float2(tilt.x * 0.8, horizon + 0.19);
    float sunDist = length(p - sunPos);
    float sun = smoothstep(0.165, 0.155, sunDist);
    float scan = smoothstep(0.15, 0.65, sin((p.y - sunPos.y) * 95.0 - u_time * 2.0) * 0.5 + 0.5);
    float3 sunCol = lerp(float3(1.0, 0.24, 0.55), float3(1.0, 0.78, 0.28), saturate((p.y - sunPos.y + 0.16) * 3.1));
    col += sunCol * sun * lerp(1.0, scan, saturate((sunPos.y - p.y) * 4.5));
    col += float3(0.75, 0.18, 0.52) * exp(-sunDist * 4.2) * 0.45;
    col += float3(0.12, 0.62, 0.95) * exp(-abs(p.y - horizon) * 18.0) * 0.55;

    // Infinite perspective floor grid below horizon
    if (p.y < horizon) {
        float depth = max(horizon - p.y, 0.002);
        float z = 0.35 / depth;
        float x = (p.x - tilt.x) * z;
        float2 g = float2(x * 1.6, z * 1.2 - u_time * 1.4);

        float2 grid = abs(frac(g - 0.5) - 0.5) / max(fwidth(g), 0.001);
        float lineMask = 1.0 - min(min(grid.x, grid.y), 1.0);
        float fade = exp(-depth * 0.2) * saturate(depth * 14.0);
        float distFade = exp(-z * 0.06);

        float pulse = 0.65 + 0.35 * sin(z * 0.7 - u_time * 3.0);
        float3 gridCol = lerp(float3(0.08, 0.85, 0.98), float3(0.92, 0.20, 0.72), saturate(sin(x * 0.25 + u_time * 0.5) * 0.5 + 0.5));
        col = lerp(col, float3(0.015, 0.012, 0.032), saturate(depth * 9.0));
        col += gridCol * lineMask * fade * distFade * pulse * 1.15;
    }

    float vig = 1.0 - dot(uv - 0.5, uv - 0.5) * 0.55;
    return float4(saturate(col * vig), 1.0);
}
