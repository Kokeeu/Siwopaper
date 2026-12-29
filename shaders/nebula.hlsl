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

float hash21(float2 p) {
    p = frac(p * float2(234.34, 435.345));
    p += dot(p, p + 34.23);
    return frac(p.x * p.y);
}

float noise(float2 p) {
    float2 i = floor(p);
    float2 f = frac(p);
    f = f * f * (3.0 - 2.0 * f);
    float a = hash21(i);
    float b = hash21(i + float2(1.0, 0.0));
    float c = hash21(i + float2(0.0, 1.0));
    float d = hash21(i + float2(1.0, 1.0));
    return lerp(lerp(a, b, f.x), lerp(c, d, f.x), f.y);
}

float fbm(float2 p) {
    float v = 0.0;
    float a = 0.5;
    float2x2 rot = float2x2(0.80, 0.60, -0.60, 0.80);
    [unroll]
    for (int i = 0; i < 4; ++i) {
        v += a * noise(p);
        p = mul(rot, p) * 2.03 + float2(13.7, 9.2);
        a *= 0.5;
    }
    return v;
}

float4 ps_main(PSInput input) : SV_TARGET {
    float2 uv = input.uv;
    float2 p = float2((uv.x - 0.5) * u_aspect, uv.y - 0.5);
    p += (u_mouse - 0.5) * 0.08;

    float t = u_time * 0.14;
    float2 q = float2(
        fbm(p * 2.1 + float2(t, -t * 0.6)),
        fbm(p * 2.1 + float2(-t * 0.7 + 4.2, t * 0.5 + 1.8))
    );
    float f = fbm(p * 2.4 + q * 2.2 + float2(t * 0.4, t * 0.25));

    float3 col = float3(0.02, 0.018, 0.045);
    col = lerp(col, float3(0.10, 0.22, 0.52), saturate(f * 1.45));
    col = lerp(col, float3(0.66, 0.18, 0.54), saturate(q.x * 1.25 - 0.2));
    col = lerp(col, float3(0.98, 0.58, 0.32), pow(saturate(f * q.y * 1.65), 2.4));

    float glow = exp(-length(p * 1.25) * 1.8);
    col += float3(0.18, 0.10, 0.28) * glow * 0.45;

    float vig = 1.0 - dot(uv - 0.5, uv - 0.5) * 0.72;
    col *= saturate(vig);
    return float4(saturate(col), 1.0);
}
