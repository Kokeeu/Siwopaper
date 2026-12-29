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
    p = frac(p * float2(123.34, 456.21));
    p += dot(p, p + 45.32);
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

float4 ps_main(PSInput input) : SV_TARGET {
    float2 uv = input.uv;
    float2 p = float2((uv.x - 0.5) * u_aspect, 0.5 - uv.y);
    float2 m = (u_mouse - 0.5) * 0.12;
    p += m;

    // Deep arctic night sky gradient
    float3 skyTop = float3(0.018, 0.032, 0.075);
    float3 skyBot = float3(0.035, 0.070, 0.135);
    float3 col = lerp(skyBot, skyTop, saturate(uv.y * 1.15));

    // Three ultra-light analytic aurora ribbons (zero heavy loops)
    float t = u_time * 0.28;

    float wave1 = sin(p.x * 2.2 + t * 1.3) * 0.12 + sin(p.x * 4.5 - t * 0.8) * 0.05;
    float band1 = exp(-abs(p.y - 0.08 - wave1) * 7.5);
    float shimmer1 = 0.55 + 0.45 * noise(float2(p.x * 4.0 + t, p.y * 2.0 - t * 0.5));
    col += float3(0.06, 0.88, 0.62) * band1 * shimmer1 * 0.72;

    float wave2 = cos(p.x * 1.7 - t * 0.9) * 0.15 + sin(p.x * 3.1 + t * 1.1) * 0.06;
    float band2 = exp(-abs(p.y + 0.04 - wave2) * 6.0);
    float shimmer2 = 0.55 + 0.45 * noise(float2(p.x * 3.2 - t * 0.8, p.y * 2.5 + t * 0.4));
    col += float3(0.18, 0.52, 0.98) * band2 * shimmer2 * 0.60;

    float wave3 = sin(p.x * 2.8 - t * 1.5 + 1.4) * 0.10;
    float band3 = exp(-abs(p.y - 0.18 - wave3) * 9.0);
    col += float3(0.62, 0.25, 0.92) * band3 * shimmer1 * 0.42;

    // Subtle crisp starfield in upper sky
    float2 starCell = floor(uv * float2(180.0 * u_aspect, 180.0));
    float starRnd = hash21(starCell);
    if (starRnd > 0.9965) {
        float twinkle = 0.55 + 0.45 * sin(u_time * (2.0 + frac(starRnd * 73.0) * 3.0) + starRnd * 50.0);
        col += float3(0.85, 0.92, 1.0) * twinkle * saturate(1.0 - uv.y * 1.35) * 0.85;
    }

    // Soft vignette + tone curve
    float vig = 1.0 - dot(uv - 0.5, uv - 0.5) * 0.65;
    col *= saturate(vig);
    col = col / (1.0 + col * 0.35);

    return float4(col, 1.0);
}
