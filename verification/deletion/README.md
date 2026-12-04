# Deletion frame comparison

Two headless GPU renderers replay the same deleted “R”, monochrome coverage mask, colours, display scale and event times. The Linux exporter uses the application's Vulkan render pipeline. The macOS runner uses the original Metalterm vertex and fragment functions from commit `6a4306a33ab287d359da516ded21c34d30b21791`, compiled with Metal 3.1 and fast math as in its build script.

The 96 frames cover all eight selectable character-scale erasures at ages 0, 8, 16, 33, 67, 101, 159, 231, 315, 483, 611 and 799 ms. The shared mask isolates particle geometry, coverage, filtering, colour, compositing and timing from differences between Pango and Core Text. Each target is 128 × 96 RGBA8 sRGB. The comparison excludes platform font rasterization, emoji, presentation timing and the rest of the terminal window.

## Capture under Linux

From the project root, choose a fresh directory for the reference bundle.

```sh
MT_DECAY_REFERENCE_DIR="$PWD/target/decay-reference" cargo test --release \
  gpu::decay_reference::export_decay_frames -- --exact --ignored --nocapture
```

Copy the resulting directory and this verification directory to a Mac with the Xcode command-line tools and Metal support. The input contains the glyph mask, original Metal-layout particle records, glyph-table entries, uniforms and frame manifest. The Vulkan readback is in `vulkan/`. Both executables append their own device information.

## Render on a Mac and compare

```sh
swift verification/deletion/metal.swift verification/deletion/original.metal target/decay-reference
python3 verification/deletion/compare.py target/decay-reference --diff-dir target/decay-diffs
```

The comparator defaults to exact equality and exits with a failure if any channel differs. Each line reports changed pixels, pixels above tolerance, maximum channel error and average absolute error. Difference files contain the absolute error of each RGBA channel. A diagnostic rerun with `--channel-tolerance 1` permits one quantization step per channel and still reports all raw differences.

## Bundled Linux evidence

`rx6800xt-vulkan.tar.xz` is a capture from an AMD Radeon RX 6800 XT. Extract it into an empty capture directory to replay on macOS without generating the Linux frames again.

```sh
mkdir -p target/decay-reference
tar xf verification/deletion/rx6800xt-vulkan.tar.xz -C target/decay-reference
```

Linux can also replay the original shader expressions on Vulkan. This test mechanically adapts MSL resource/entry-point syntax to HLSL and compiles the original effect bodies with glslang. It uses separate native particle and glyph buffers, the original 64-byte uniform layout, a separate R8 mask, and an independent graphics pipeline. It requires `glslangValidator`, `spirv-val`, and a Vulkan backend supporting passthrough SPIR-V in test builds.

```sh
export MT_DECAY_REFERENCE_DIR="$PWD/target/decay-reference"
cargo test --release gpu::decay_reference::replay_original_expressions -- --exact --ignored --nocapture
python3 verification/deletion/compare.py "$MT_DECAY_REFERENCE_DIR" --reference vulkan-original
MT_DECAY_COMPILER_MODE=literal cargo test --release gpu::decay_reference::replay_original_expressions -- --exact --ignored --nocapture
python3 verification/deletion/compare.py "$MT_DECAY_REFERENCE_DIR" --reference vulkan-original-literal
```

The two original-expression compilations exercise the effect of arithmetic optimization. On the captured RX 6800 XT, glslang 16.6.0 with optimization disabled (`-Od`) matched 95 of 96 frames exactly. One pixel in Sublime at 159 ms differed by one channel level. With the default HLSL optimization, 94 frames matched exactly. The same Sublime pixel and 13 pixels in Unravel at 101 ms differed, all by at most one channel level. All 12 Shatter frames matched exactly in both runs. `local-comparison.tsv` gives the measured counts for every frame. Only the macOS runner can establish the original Apple compiler/Metal GPU result.
