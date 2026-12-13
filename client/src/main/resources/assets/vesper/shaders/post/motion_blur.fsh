#version 330

// Vesper motion blur (our own shader). One pass, two modes:
//   mode 0 "Frame blend": the output keeps a share of the previous output (an exponential trail). Params.x is that
//          share, already adjusted on the CPU for the frame time, so 60 and 240 fps leave the same trail.
//   mode 1 "Camera motion": samples along the screen-space motion of the camera's rotation this frame (Dir.xy, in
//          UV, already scaled to a fixed exposure time on the CPU), a tent-weighted line through the pixel.
// Pixels that did not change since the previous raw frame while the camera turned (the held item, anything fixed to
// the screen) are left sharp: Params.z enables that mask.

uniform sampler2D CurrentSampler;
uniform sampler2D HistorySampler;
uniform sampler2D PreviousSampler;

layout(std140) uniform MotionBlurConfig {
    vec4 Params; // x: history share (mode 0), y: mode, z: static mask on, w: samples (mode 1)
    vec4 Dir;    // xy: blur vector in UV (mode 1), z: mask threshold
};

in vec2 texCoord;

out vec4 fragColor;

void main() {
    vec4 cur = texture(CurrentSampler, texCoord);
    float keep = 1.0;
    if (Params.z > 0.5) {
        // how much the neighbourhood changed since the previous raw frame (9 taps, 6 px apart): a per-pixel test
        // left hard-edged islands in repeating textures (leaves) where single pixels happen to match; an area test
        // only stays "static" where the whole patch holds still (the held item, anything fixed to the screen)
        vec2 px = 6.0 / vec2(textureSize(CurrentSampler, 0));
        float d = 0.0;
        for (int j = -1; j <= 1; j++) for (int i = -1; i <= 1; i++) {
            vec2 tc = clamp(texCoord + vec2(float(i), float(j)) * px, vec2(0.0), vec2(1.0));
            vec3 a = texture(CurrentSampler, tc).rgb;
            vec3 b = texture(PreviousSampler, tc).rgb;
            vec3 e = abs(a - b);
            d += max(max(e.r, e.g), e.b);
        }
        d /= 9.0;
        // 0 = static on screen (keep sharp), 1 = moving
        keep = smoothstep(Dir.z, Dir.z * 4.0, d);
    }
    vec3 outc;
    if (Params.y < 0.5) {
        vec3 hist = texture(HistorySampler, texCoord).rgb;
        outc = mix(cur.rgb, hist, Params.x * keep);
    } else {
        int n = int(Params.w);
        vec3 acc = vec3(0.0);
        float wsum = 0.0;
        for (int i = 0; i < 32; i++) {
            if (i >= n) break;
            float t = (float(i) + 0.5) / float(n) - 0.5;   // -0.5 .. 0.5
            float w = 1.0 - abs(t) * 1.6;                  // tent, centre-heavy
            acc += texture(CurrentSampler, clamp(texCoord + Dir.xy * t, vec2(0.0), vec2(1.0))).rgb * w;
            wsum += w;
        }
        outc = mix(cur.rgb, acc / max(wsum, 1e-4), keep);
    }
    fragColor = vec4(outc, 1.0);
}
