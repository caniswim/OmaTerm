"""Compile the original MSL expressions to SPIR-V through HLSL interface adaptation."""
from pathlib import Path
import re
import subprocess
import sys

src = Path(__file__).with_name("original.metal").read_text()
output = Path(sys.argv[1])
output.mkdir(parents=True, exist_ok=True)
mode = sys.argv[2] if len(sys.argv) > 2 else "optimized"
if mode not in ("literal", "optimized"):
    sys.exit("compiler mode must be literal or optimized")
# Keep both shader function bodies, replacing the API-specific interface and intrinsic names.
src = src.replace("#include <metal_stdlib>", "").replace("using namespace metal;", "")
src = re.sub(r"\bconstant (uint|float)", r"static const \1", src)
src = src.replace("float4 position [[position]];", "float4 position : SV_Position;")
start = src.index("struct DecayOut {")
end = src.index("};", start)
fields = src[start:end].splitlines()
location = 0
for i, line in enumerate(fields):
    m = re.fullmatch(r"(\s*)(float[234]?|uint)\s+(\w+);", line)
    if m:
        spaces, kind, name = m.groups()
        qualifier = "nointerpolation " if kind == "uint" else ""
        fields[i] = f"{spaces}{qualifier}{kind} {name} : TEXCOORD{location};"
        location += 1
src = src[:start] + "\n".join(fields) + "\n" + src[end:]
start = src.index("vertex DecayOut")
end = src.index("{", start)
src = src[:start] + """
[[vk::binding(0)]] StructuredBuffer<Particle> parts;
[[vk::binding(1)]] StructuredBuffer<GlyphEntry> glyphs;
[[vk::binding(2)]] ConstantBuffer<DecayUniforms> U;
DecayOut decay_vertex(uint vid:SV_VertexID, uint iid:SV_InstanceID)
""" + src[end:]
start = src.index("fragment float4 decay_fragment")
end = src.index("{", start)
src = src[:start] + """
[[vk::binding(3)]] Texture2D<float4> atlas;
[[vk::binding(4)]] Texture2D<float4> colourTex;
[[vk::binding(5)]] SamplerState s;
float2 atlasDimensions() { uint w,h; atlas.GetDimensions(w,h); return float2(w,h); }
float4 decay_fragment(DecayOut varyings) : SV_Target
""" + src[end:]
src = src.replace("    constexpr sampler s(filter::linear, address::clamp_to_edge);", "")
src = re.sub(r"\bin\.", "varyings.", src)
src = re.sub(r"\bout\b", "result", src)
src = re.sub(r"\bmix\(", "lerp(", src)
src = re.sub(r"\bfract\(", "frac(", src)
src = src.replace(".sample(", ".Sample(")
src = src.replace("atlas.get_width()", "atlasDimensions().x").replace("atlas.get_height()", "atlasDimensions().y")
shader = output / "original.hlsl"
shader.write_text(src)
for stage, entry in (("vert", "decay_vertex"), ("frag", "decay_fragment")):
    binary = output / f"{stage}.spv"
    # wgpu uses a negative-height Vulkan viewport, matching Metal's Y-up NDC.
    cmd = ["glslangValidator", "-D", "-V", "--target-env", "vulkan1.1",
           "-S", stage, "-e", entry, "-o", str(binary), str(shader)]
    if mode == "literal":
        cmd.insert(1, "-Od")
    subprocess.run(cmd, check=True)
    subprocess.run(["spirv-val", "--target-env", "vulkan1.1", str(binary)], check=True)
