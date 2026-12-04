// Replay the exported particle, glyph and clock records with unmodified Metalterm MSL.
import Foundation
import Metal

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}
let args = CommandLine.arguments
guard args.count == 3 else { fail("Usage: swift metal.swift ORIGINAL.metal CAPTURE_DIR") }
let root = URL(fileURLWithPath: args[2], isDirectory: true)
let input = root.appendingPathComponent("input", isDirectory: true)
let output = root.appendingPathComponent("metal", isDirectory: true)
guard !FileManager.default.fileExists(atPath: output.path) else { fail("Select a capture without an existing metal/ directory") }
try FileManager.default.createDirectory(at: output, withIntermediateDirectories: false)
guard let gpu = MTLCreateSystemDefaultDevice(), let queue = gpu.makeCommandQueue() else { fail("Metal device unavailable") }
let options = MTLCompileOptions()
options.languageVersion = .version3_1
options.fastMathEnabled = true  // Metalterm build.rs: -std=metal3.1 -ffast-math
let library = try gpu.makeLibrary(source: String(contentsOfFile: args[1], encoding: .utf8), options: options)
let config = MTLRenderPipelineDescriptor()
config.vertexFunction = library.makeFunction(name: "decay_vertex")
config.fragmentFunction = library.makeFunction(name: "decay_fragment")
let color = config.colorAttachments[0]!
color.pixelFormat = .rgba8Unorm_srgb
color.isBlendingEnabled = true
color.sourceRGBBlendFactor = .one
color.sourceAlphaBlendFactor = .one
color.destinationRGBBlendFactor = .oneMinusSourceAlpha
color.destinationAlphaBlendFactor = .oneMinusSourceAlpha
let pipeline = try gpu.makeRenderPipelineState(descriptor: config)
func file(_ name: String) throws -> Data { try Data(contentsOf: input.appendingPathComponent(name)) }
func shared(_ data: Data) -> MTLBuffer {
    data.withUnsafeBytes { bytes in
        guard let ptr = bytes.baseAddress,
              let result = gpu.makeBuffer(bytes: ptr, length: bytes.count, options: .storageModeShared)
        else { fail("Invalid buffer (\(bytes.count) bytes)") }
        return result
    }
}
func finish(_ cb: MTLCommandBuffer) {
    cb.commit()
    cb.waitUntilCompleted()
    guard cb.status == .completed else { fail("GPU execution failed: \(String(describing: cb.error))") }
}
let dimensions = try String(contentsOf: input.appendingPathComponent("scene.txt"), encoding: .utf8)
    .split(whereSeparator: { $0.isWhitespace }).compactMap { Int($0) }
guard dimensions.count == 4 else { fail("Invalid scene header") }
let (width,height,edge) = (dimensions[0],dimensions[1],dimensions[2])
let mask = try file("coverage.r8")
guard mask.count == edge*edge && edge % 256 == 0 else { fail("Invalid mask") }
let texDesc = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .r8Unorm,width: edge,height: edge,mipmapped: false)
texDesc.storageMode = .private
texDesc.usage = .shaderRead
guard let atlas = gpu.makeTexture(descriptor: texDesc),
      let upload = queue.makeCommandBuffer(), let blit = upload.makeBlitCommandEncoder() else { fail("Mask upload failed") }
let staging = shared(mask)
blit.copy(from: staging, sourceOffset: 0, sourceBytesPerRow: edge, sourceBytesPerImage: edge*edge,
          sourceSize: MTLSize(width: edge,height: edge,depth: 1), to: atlas, destinationSlice: 0,
          destinationLevel: 0, destinationOrigin: MTLOrigin(x:0,y:0,z:0))
blit.endEncoding()
finish(upload)
let targetDesc = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .rgba8Unorm_srgb,width: width,height: height,mipmapped: false)
targetDesc.storageMode = .private
targetDesc.usage = .renderTarget
let pitch = ((width * 4 + 255) / 256) * 256
guard let target = gpu.makeTexture(descriptor: targetDesc),
      let readback = gpu.makeBuffer(length: pitch*height, options: .storageModeShared) else { fail("Target allocation failed") }
let glyphs = shared(try file("glyphs.bin"))
let rows = try String(contentsOf: input.appendingPathComponent("frames.txt"), encoding: .utf8).split(separator: "\n")
for row in rows {
    let columns = row.split(separator: " ").map(String.init)
    guard columns.count == 3 else { fail("Invalid frame manifest") }
    let particles = try file(columns[0] + ".bin")
    let uniforms = try file("clock-" + columns[1] + ".bin")
    guard particles.count > 0 && particles.count % 48 == 0 && uniforms.count == 64 else { fail("Invalid MSL records") }
    let pass = MTLRenderPassDescriptor()
    pass.colorAttachments[0].texture = target
    pass.colorAttachments[0].loadAction = .clear
    pass.colorAttachments[0].storeAction = .store
    pass.colorAttachments[0].clearColor = MTLClearColor(red: 0,green: 0,blue: 0,alpha: 1)
    guard let cb = queue.makeCommandBuffer(), let encoder = cb.makeRenderCommandEncoder(descriptor: pass) else { fail("Encoder unavailable") }
    encoder.setRenderPipelineState(pipeline)
    encoder.setVertexBuffer(shared(particles),offset: 0,index: 0)
    encoder.setVertexBuffer(glyphs,offset: 0,index: 1)
    encoder.setVertexBuffer(shared(uniforms),offset: 0,index: 2)
    encoder.setFragmentTexture(atlas,index: 0)
    encoder.setFragmentTexture(atlas,index: 1)
    encoder.drawPrimitives(type: .triangleStrip,vertexStart: 0,vertexCount: 4,instanceCount: particles.count / 48)
    encoder.endEncoding()
    guard let copy = cb.makeBlitCommandEncoder() else { fail("Readback encoder unavailable") }
    copy.copy(from: target,sourceSlice: 0,sourceLevel: 0,sourceOrigin: MTLOrigin(x:0,y:0,z:0),
              sourceSize: MTLSize(width:width,height:height,depth:1),to: readback,destinationOffset: 0,
              destinationBytesPerRow: pitch,destinationBytesPerImage: pitch*height)
    copy.endEncoding()
    finish(cb)
    var rgba = Data()
    for y in 0..<height {
        rgba.append(readback.contents().advanced(by: y*pitch).assumingMemoryBound(to: UInt8.self),count: width*4)
    }
    try rgba.write(to: output.appendingPathComponent(columns[2]))
}
try Data((gpu.name+"\n").utf8).write(to: output.appendingPathComponent("device.txt"))
print("Rendered \(rows.count) frames on \(gpu.name).")
