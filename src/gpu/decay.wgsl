override encoded_output: bool = false;
fn srgb(c: vec3f) -> vec3f {
    return select(1.055*pow(max(c,vec3f(0.0)),vec3f(1.0/2.4))-0.055,12.92*c,c<=vec3f(0.0031308));
}
// Translation of the fourteen deletion effects in upstream shaders/decay.metal.
struct Uniforms {
    viewport:vec2f, time_ms:u32, scale:f32,
    accent:vec4f, dim:vec4f,
};
@group(0) @binding(0) var atlas:texture_2d<f32>;
@group(0) @binding(1) var smp:sampler;
@group(0) @binding(2) var<uniform> u:Uniforms;
struct ParticleOut {
    @builtin(position) pos:vec4f,
    @location(0) uv:vec2f, @location(1) local:vec2f,
    @location(2) tint:vec4f,
    @location(3) @interpolate(flat) kind:u32, @location(4) @interpolate(flat) mode:u32,
    @location(5) soften:f32, @location(6) q:f32,
};
@vertex fn vs(@builtin(vertex_index) vid:u32,
    @location(0) trajectory:vec4f, @location(1) glyph:vec4f, @location(2) uv_rect:vec4f,
    @location(3) fg:vec4f, @location(4) birth:u32, @location(5) effect:u32,
    @location(6) kind:u32, @location(7) life0:f32) -> ParticleOut {
    let t=f32(u.time_ms-birth)*0.001;
    let life=life0-1.45*t;
    let mode=effect&0xffu;
    let piece=(effect>>8u)&0xffu;
    let payload=effect>>16u;
    let seed=f32(payload)/65535.0;
    let q=saturate(t/max(life0/1.45,0.001));
    let corner=vec2f(f32(vid&1u),f32((vid>>1u)&1u));
    var pos=trajectory.xy;
    var sz=glyph.zw;
    var uv=uv_rect.xy;
    var uvsz=uv_rect.zw;
    var alpha=1.0;
    var tint=fg.rgb;
    var soften=0.0;
    if mode==12u {
        pos+=trajectory.zw*t+vec2f(0,0.5*52.0*u.scale*t*t);
        if kind!=0u {pos+=glyph.xy;} else {sz=vec2f(f32(payload)/256.0);}
        alpha=life*life;
    } else if kind==0u {
        let cell=trajectory.zw;
        if mode==1u {
            let dot_size=2.4*u.scale;
            pos+=vec2f(cell.x*0.5-dot_size*0.5,-cell.y*0.4-dot_size*0.5);
            sz=vec2f(dot_size);
            alpha=select((1.0-(q-0.5)/0.5)*0.95,0.0,q<0.5);
        } else {
            let k=f32(piece-7u);
            let phase=fract(seed*13.7+k*0.31);
            sz=vec2f(1.4*u.scale);
            pos+=vec2f(phase*cell.x,-cell.y*0.4-q*q*17.0*u.scale-k*2.5*u.scale);
            alpha=(1.0-q)*0.65;
        }
        tint=u.accent.rgb;
    } else {
        pos+=glyph.xy;
        switch mode {
            case 2u: { // Undertow
                let e=1.0-pow(1.0-q,3.0);
                let scale=vec2f(max(0.04,1.0-e*0.96),1.0+e*0.20);
                pos.y-=sz.y*(scale.y-1.0)*0.5;sz*=scale;
                alpha=1.0-q*q;tint=mix(tint,u.accent.rgb,min(1.0,q*1.6));
            }
            case 4u: { // Bleed
                alpha=(1.0-q)*(1.0-q);pos.y-=q*1.2*u.scale;tint=mix(tint,u.accent.rgb,q);
            }
            case 5u: { // Unravel
                let band=f32(piece);let jitter=fract(seed*97.0+band*0.31);
                let bq=saturate((q-jitter*0.22)/(1.0-jitter*0.22));
                let h=sz.y/6.0;
                pos.y+=band*h+(band-3.0)*bq*0.5*u.scale;
                sz.y=h;uv.y+=uvsz.y*band/6.0;uvsz.y/=6.0;
                pos.x+=select(1.0,-1.0,(piece&1u)==0u)*bq*bq*(11.0+jitter*14.0)*u.scale;
                alpha=(1.0-bq)*(1.0-bq);tint=mix(tint,u.dim.rgb,bq*0.7);
            }
            case 1u: { // Iris
                let a=saturate(q/0.62);let b=saturate((q-0.48)/0.52);
                let scale=vec2f(1.0-b*0.95,1.0-a*0.93);
                pos+=sz*(1.0-scale)*0.5;sz*=scale;alpha=1.0-q*0.30;
            }
            case 6u: { // Recede
                let e=q*q;let scale=1.0-e*0.5;
                pos+=sz*(1.0-scale)*0.5;sz*=scale;
                alpha=(1.0-q)*(1.0-q*0.4);tint=mix(tint,u.dim.rgb,q);soften=e*2.6;
            }
            case 3u: { // Echo
                let k=f32(piece);let eq=saturate((q-k*0.13)/(1.0-k*0.13));
                pos.x+=-(1.0-(1.0-eq)*(1.0-eq))*7.0*u.scale*(1.0-k*0.24);
                alpha=(1.0-eq)*select(0.30,1.0,piece==0u);tint=select(u.accent.rgb,tint,piece==0u);
            }
            case 7u: { // Sublime
                let band=f32(piece);let bq=saturate((q-(band/7.0)*0.42)/0.56);
                let h=sz.y/7.0;pos.y+=band*h-bq*bq*10.0*u.scale;
                pos.x+=sin(t/0.190+band*1.7)*bq*1.3*u.scale;
                sz.y=h;uv.y+=uvsz.y*band/7.0;uvsz.y/=7.0;
                alpha=pow(1.0-bq,1.6);tint=mix(tint,u.accent.rgb,bq*0.5);
            }
            case 8u: { // Reverse
                let scale=1.0-q*0.22;pos+=sz*(1.0-scale)*0.5;sz*=scale;
                alpha=(1.0-q)*(1.0-q);tint=mix(tint,u.dim.rgb,q);
            }
            case 9u: { // Sweep
                let keep=1.0-q;sz.x*=keep;uvsz.x*=keep;alpha=keep;tint=select(tint,u.accent.rgb,q>0.55);
            }
            case 10u: { // Drain
                let cut=q*sz.y;pos.y+=cut;sz.y-=cut;uv.y+=uvsz.y*q;uvsz.y*=1.0-q;alpha=1.0-q;
            }
            case 11u: {alpha=(1.0-q)*(1.0-q);} // Dissolve
            case 13u: {pos.y+=sz.y*q*0.5;sz.y*=1.0-q;alpha=1.0-0.85*q;} // Collapse
            case 14u: {
                pos.y+=q*q*150.0*u.scale;pos.x+=(seed-0.5)*9.0*q*u.scale;alpha=1.0-q*q;
            }
            default: {}
        }
    }
    var o:ParticleOut;
    let v=pos+corner*sz;
    o.pos=select(vec4f(v/u.viewport*vec2f(2,-2)+vec2f(-1,1),0,1),vec4f(0,0,2,1),life<=0.0);
    o.tint=vec4f(select(tint,srgb(tint),encoded_output),alpha*u.accent.a);o.kind=kind;o.mode=mode;o.local=corner;o.q=q;
    o.uv=uv+corner*uvsz;o.soften=soften;
    return o;
}
@fragment fn fs(i:ParticleOut)->@location(0) vec4f {
    var mask=1.0;
    if i.mode==11u {
        let cell=floor(i.local*13.0);
        let noise=fract(sin(dot(cell,vec2f(12.9898,78.233)))*43758.5453);
        mask=smoothstep(i.q-0.12,i.q+0.08,noise);
    }
    if i.kind==0u {
        let a=saturate(mask*i.tint.a);return vec4f(i.tint.rgb*a,a);
    }
    let sample0=textureSampleLevel(atlas,smp,i.uv,0);
    if i.kind==3u {
        if encoded_output { return vec4f(srgb(sample0.rgb), sample0.a)*saturate(mask*i.tint.a); }
        return sample0*saturate(mask*i.tint.a);
    }
    var coverage=sample0.a;
    if i.soften>0.0 {
        let d=vec2f(i.soften)/vec2f(textureDimensions(atlas));
        coverage=(coverage*2.0+textureSampleLevel(atlas,smp,i.uv+vec2f(d.x,0),0).a
            +textureSampleLevel(atlas,smp,i.uv-vec2f(d.x,0),0).a
            +textureSampleLevel(atlas,smp,i.uv+vec2f(0,d.y),0).a
            +textureSampleLevel(atlas,smp,i.uv-vec2f(0,d.y),0).a)/6.0;
    }
    let a=saturate(coverage*mask*i.tint.a);return vec4f(i.tint.rgb*a,a);
}
