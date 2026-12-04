// Metalterm's cell/decay shaders blend premultiplied light into an sRGB drawable.
@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var atlas_sampler: sampler;
@group(0) @binding(2) var<uniform> view: vec4f; // viewport width/height, feed offset, background alpha (u16)

override encoded_output: bool = false;
fn srgb(c: vec3f) -> vec3f {
    return select(1.055*pow(max(c,vec3f(0.0)),vec3f(1.0/2.4))-0.055,12.92*c,c<=vec3f(0.0031308));
}

struct Varying {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    @location(1) tint: vec4f,
    @location(2) @interpolate(flat) mode:u32,
    @location(3) rule:vec3f,
};

fn linear(c: vec3f) -> vec3f {
    return select(pow((c + 0.055)/1.055,vec3f(2.4)),c/12.92,c<=vec3f(0.04045));
}

@vertex fn vs(@builtin(vertex_index) vertex:u32, @location(0) rect:vec4f,
    @location(1) uv_rect:vec4f, @location(2) fg:vec4f, @location(3) heat:f32,
    @location(4) mode:u32) -> Varying {
    let corner = vec2f(f32(vertex & 1u),f32((vertex>>1u) & 1u));
    let p = (rect.xy + vec2f(0.0, view.z)) + rect.zw * corner;
    var o:Varying;
    o.pos = vec4f(p / view.xy * vec2f(2,-2) + vec2f(-1,1),0,1);
    o.uv = uv_rect.xy + uv_rect.zw * corner;
    o.tint = vec4f(mix(linear(fg.rgb),linear(vec3f(1,0.8157,0.6353)),heat),fg.a);
    if encoded_output {
        o.tint = vec4f(select(srgb(o.tint.rgb), fg.rgb, heat == 0.0), fg.a);
    }
    o.mode = mode;
    o.rule = vec3f(p.x,corner.y,uv_rect.x);
    return o;
}

@fragment fn background(i:Varying) -> @location(0) vec4f {
    let alpha = select(u32(view.w), 65535u, i.rule.z > 0.0);
    let rgb = vec3u(round(i.tint.rgb * 255.0));
    let premult = ((rgb * 257u * alpha) / 65535u) >> vec3u(8);
    return vec4f(vec3f(premult), f32(alpha >> 8u)) / 255.0;
}

@fragment fn fs(i:Varying) -> @location(0) vec4f {
    var coverage = 1.0;
    if i.mode == 0u { return vec4f(i.tint.rgb*i.tint.a,i.tint.a); }
    let texel = textureSampleLevel(atlas,atlas_sampler,i.uv,0);
    if i.mode == 1u { coverage = select(pow(texel.a,1.0/1.4), texel.a, encoded_output); }
    if i.mode == 2u { coverage = texel.a; }
    if i.mode == 3u {
        if encoded_output { return vec4f(srgb(texel.rgb),texel.a) * i.tint.a; }
        return texel * i.tint.a;
    }
    if i.mode == 4u { coverage = select(0.0,1.0,i.rule.y < 1.0/3.0 || i.rule.y > 2.0/3.0); }
    if i.mode == 5u {
        let thickness=i.rule.z; let band=3.0*thickness;
        let wave=band*0.5 + sin(i.rule.x/max(thickness*6.0,4.0)*6.2831853)*(band-thickness)*0.5;
        let dist=abs(i.rule.y*band-wave);
        coverage=1.0-smoothstep(thickness*0.5-fwidth(dist),thickness*0.5+fwidth(dist),dist);
    }
    if i.mode == 6u { coverage=select(0.0,1.0,fract(i.rule.x/max(2.0*i.rule.z,2.0))<0.5); }
    if i.mode == 7u { coverage=select(0.0,1.0,fract(i.rule.x/max(6.0*i.rule.z,6.0))<0.6); }
    let a = clamp(coverage*i.tint.a,0.0,1.0);
    return vec4f(i.tint.rgb*a,a);
}
