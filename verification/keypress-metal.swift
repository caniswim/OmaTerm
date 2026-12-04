// swift verification/keypress-metal.swift upstream/shaders/keypress.h > metal.tsv
import Foundation
import Metal

func fail(_ message: String) -> Never { FileHandle.standardError.write(Data((message + "\n").utf8)); exit(1) }
guard CommandLine.arguments.count == 2, let device = MTLCreateSystemDefaultDevice() else { fail("Requires original keypress.h and a Metal GPU") }
let original = try String(contentsOfFile: CommandLine.arguments[1], encoding: .utf8)
let probe = """
kernel void sample_keys(device float *out [[buffer(0)]], uint i [[thread_position_in_grid]]) {
    uint tick = i % 145, speedIndex = (i / 145) % 4, variant = i / 580;
    const float speeds[] = {0.5f,240.0f/260.0f,1.0f,2.0f};
    float age = float(tick)/144.0f, s = speeds[speedIndex];
    KeypressEntrance e = keypressEntrance(variant,age,s,12.5f,27.0f);
    device float* p = out + i*11;
    p[0]=float(variant); p[1]=s; p[2]=age; p[3]=e.alpha; p[4]=e.offset.x; p[5]=e.offset.y;
    p[6]=e.scale.x; p[7]=e.scale.y; p[8]=e.anchor.x; p[9]=e.anchor.y; p[10]=e.warm;
}
"""
let lib = try device.makeLibrary(source: original + "\n" + probe, options: nil)
guard let function = lib.makeFunction(name: "sample_keys"), let queue = device.makeCommandQueue(),
      let command = queue.makeCommandBuffer(), let encoder = command.makeComputeCommandEncoder() else { fail("Metal command setup failed") }
let pipeline = try device.makeComputePipelineState(function: function)
let count = 10 * 4 * 145
guard let output = device.makeBuffer(length: count * 11 * 4, options: .storageModeShared) else { fail("MTLBuffer allocation failed") }
encoder.setComputePipelineState(pipeline)
encoder.setBuffer(output, offset: 0, index: 0)
encoder.dispatchThreads(MTLSize(width:count,height:1,depth:1), threadsPerThreadgroup:MTLSize(width:pipeline.threadExecutionWidth,height:1,depth:1))
encoder.endEncoding()
command.commit()
command.waitUntilCompleted()
guard command.status == .completed else { fail("Metal kernel failed") }
let data = output.contents().assumingMemoryBound(to: Float.self)
for i in 0..<count {
    print((0..<11).map { String(data[i*11+$0]) }.joined(separator: " "))
}
