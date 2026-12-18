// metal_compute_bench.swift — apples-to-apples GPU vs CPU comparison on macOS.
//
// Build (no Xcode project required; Apple Command Line Tools include Swift and
// the Metal runtime):
//   swiftc -O -swift-version 5 tools/metal_compute_bench.swift \
//       -o target/metal_compute_bench
//
// Run:
//   ./target/metal_compute_bench --out docs/gpu-results/compute-bench.json
//
// Both implementations run the exact same recurrence over the same Float32
// input, for the same number of iterations, and write the same output shape:
//
//   x <- 0.55 * sin(1.37*x + 0.19) + 0.45 * cos(0.73*x - 0.31) + 0.0001
//
// CPU reference: scalar Swift loops compiled with -O. The multi-thread
// reference splits the array across all logical CPUs with Dispatch. The GPU
// kernel uses one Metal thread per element. Outputs are compared element by
// element. Timing excludes buffer copies and CPU reference checks.

import Foundation
import Metal
import Dispatch
import Darwin

struct Config {
    var count = 1 << 22        // 4,194,304 floats = 16 MiB input
    var iterations: UInt32 = 16
    var trials = 3
    var threads = ProcessInfo.processInfo.activeProcessorCount
    var out = "compute_bench.json"
}

func usage() -> String {
    return """
    metal_compute_bench — Metal compute vs scalar CPU reference

    OPTIONS:
        --count N         elements (default 4194304)
        --iterations N    recurrence iterations (default 16)
        --trials N        timed repeats per implementation (default 3)
        --threads N       logical CPU threads for the parallel reference (default activeProcessorCount)
        --out PATH        JSON report path (default compute_bench.json)
        -h, --help        show this help
    """
}

var config = Config()
var arguments = Array(CommandLine.arguments.dropFirst())
while !arguments.isEmpty {
    let argument = arguments.removeFirst()
    func next(_ flag: String) -> String {
        guard !arguments.isEmpty else {
            FileHandle.standardError.write(Data("missing value for \(flag)\n".utf8))
            exit(2)
        }
        return arguments.removeFirst()
    }
    switch argument {
    case "-h", "--help":
        print(usage())
        exit(0)
    case "--count":
        let text = next(argument)
        guard let value = Int(text), value > 0 else { fail("--count must be a positive integer") }
        config.count = value
    case "--iterations":
        let text = next(argument)
        guard let value = UInt32(text), value > 0 else { fail("--iterations must be a positive integer") }
        config.iterations = value
    case "--trials":
        let text = next(argument)
        guard let value = Int(text), value > 0 else { fail("--trials must be a positive integer") }
        config.trials = value
    case "--threads":
        let text = next(argument)
        guard let value = Int(text), value > 0 else { fail("--threads must be a positive integer") }
        config.threads = value
    case "--out":
        config.out = next(argument)
    default:
        fail("unknown argument: \(argument)")
    }
}

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data(("metal_compute_bench: " + message + "\n").utf8))
    exit(2)
}

func sysctlString(_ name: String) -> String? {
    var size = 0
    guard sysctlbyname(name, nil, &size, nil, 0) == 0, size > 0 else { return nil }
    var buffer = [CChar](repeating: 0, count: size + 1)
    guard sysctlbyname(name, &buffer, &size, nil, 0) == 0 else { return nil }
    return String(cString: buffer)
}

func sysctlInt(_ name: String) -> Int? {
    var value: Int32 = 0
    var size = MemoryLayout<Int32>.size
    guard sysctlbyname(name, &value, &size, nil, 0) == 0 else { return nil }
    return Int(value)
}

func elapsedSeconds(since start: UInt64) -> Double {
    return Double(DispatchTime.now().uptimeNanoseconds - start) / 1e9
}

func makeInput(count: Int) -> [Float] {
    // Deterministic, bounded, non-trivial input covering roughly [-3, 3].
    var input = [Float](repeating: 0, count: count)
    for i in 0..<count {
        let block = Float((i >> 12) % 17)
        input[i] = Float(i & 0xfff) * (6.0 / 4096.0) - 3.0 + block * 0.013
    }
    return input
}

@inline(__always)
func step(_ value: Float) -> Float {
    let x = value
    return 0.55 * sinf(1.37 * x + 0.19) + 0.45 * cosf(0.73 * x - 0.31) + 0.0001
}

func runCPUSingle(input: [Float], iterations: UInt32) -> [Float] {
    var output = input
    output.withUnsafeMutableBufferPointer { buffer in
        guard let base = buffer.baseAddress else { return }
        let n = buffer.count
        for i in 0..<n {
            var x = base[i]
            var iteration: UInt32 = 0
            while iteration < iterations {
                x = step(x)
                iteration += 1
            }
            base[i] = x
        }
    }
    return output
}

func runCPUMultithread(input: [Float], iterations: UInt32, threads: Int) -> [Float] {
    var output = input
    let workerCount = min(max(1, threads), max(1, input.count))
    output.withUnsafeMutableBufferPointer { buffer in
        guard let base = buffer.baseAddress else { return }
        let n = buffer.count
        DispatchQueue.concurrentPerform(iterations: workerCount) { worker in
            let start = n * worker / workerCount
            let end = n * (worker + 1) / workerCount
            if start >= end { return }
            var i = start
            while i < end {
                var x = base[i]
                var iteration: UInt32 = 0
                while iteration < iterations {
                    x = step(x)
                    iteration += 1
                }
                base[i] = x
                i += 1
            }
        }
    }
    return output
}

let shaderSource = """
#include <metal_stdlib>
using namespace metal;

kernel void iterate(device float *data [[buffer(0)]],
                    constant uint &iterations [[buffer(1)]],
                    uint gid [[thread_position_in_grid]])
{
    float x = data[gid];
    for (uint i = 0; i < iterations; ++i) {
        x = 0.55f * sin(1.37f * x + 0.19f) + 0.45f * cos(0.73f * x - 0.31f) + 0.0001f;
    }
    data[gid] = x;
}
"""

guard let device = MTLCreateSystemDefaultDevice() else {
    fail("no Metal device available")
}
guard let queue = device.makeCommandQueue() else {
    fail("cannot create a Metal command queue")
}

let library: MTLLibrary
do {
    library = try device.makeLibrary(source: shaderSource, options: nil)
} catch {
    fail("cannot compile Metal shader: \(error)")
}
guard let function = library.makeFunction(name: "iterate") else {
    fail("Metal shader function 'iterate' was not found")
}
let pipeline: MTLComputePipelineState
do {
    pipeline = try device.makeComputePipelineState(function: function)
} catch {
    fail("cannot create Metal compute pipeline: \(error)")
}

let count = config.count
let byteCount = count * MemoryLayout<Float>.stride
let input = makeInput(count: count)
guard let buffer = device.makeBuffer(length: byteCount, options: .storageModeShared) else {
    fail("cannot allocate \(byteCount) byte Metal buffer")
}

let threadgroupWidth = min(256, pipeline.maxTotalThreadsPerThreadgroup)
let threadsPerThreadgroup = MTLSize(width: threadgroupWidth, height: 1, depth: 1)
let threadgroups = MTLSize(width: (count + threadgroupWidth - 1) / threadgroupWidth, height: 1, depth: 1)
var iterations = config.iterations

func resetGPUBuffer() {
    input.withUnsafeBytes { raw in
        guard let source = raw.baseAddress else { return }
        buffer.contents().copyMemory(from: source, byteCount: byteCount)
    }
}

/// Submit one GPU run, wait for completion, and return timing + status.
func runGPUOnce() -> (wallMs: Double, gpuMs: Double?, status: String) {
    resetGPUBuffer()
    guard let commandBuffer = queue.makeCommandBuffer() else {
        fail("cannot create Metal command buffer")
    }
    guard let encoder = commandBuffer.makeComputeCommandEncoder() else {
        fail("cannot create Metal compute encoder")
    }
    encoder.setComputePipelineState(pipeline)
    encoder.setBuffer(buffer, offset: 0, index: 0)
    encoder.setBytes(&iterations, length: MemoryLayout<UInt32>.size, index: 1)
    encoder.dispatchThreadgroups(threadgroups, threadsPerThreadgroup: threadsPerThreadgroup)
    encoder.endEncoding()

    let start = DispatchTime.now().uptimeNanoseconds
    commandBuffer.commit()
    commandBuffer.waitUntilCompleted()
    let wall = elapsedSeconds(since: start)
    let gpu = commandBuffer.gpuEndTime > commandBuffer.gpuStartTime
        ? commandBuffer.gpuEndTime - commandBuffer.gpuStartTime
        : nil
    let status: String
    switch commandBuffer.status {
    case .completed: status = "completed"
    case .error: status = "error: \(String(describing: commandBuffer.error))"
    case .notEnqueued: status = "notEnqueued"
    case .enqueued: status = "enqueued"
    case .committed: status = "committed"
    case .scheduled: status = "scheduled"
    @unknown default: status = "unknown"
    }
    return (wall * 1000.0, gpu.map { $0 * 1000.0 }, status)
}

func gpuOutput() -> [Float] {
    let pointer = buffer.contents().bindMemory(to: Float.self, capacity: count)
    return Array(UnsafeBufferPointer(start: pointer, count: count))
}

func maxAbsError(_ lhs: [Float], _ rhs: [Float]) -> (maxAbs: Float, maxAbsIndex: Int, finite: Bool) {
    var maximum: Float = 0
    var index = -1
    var finite = true
    for i in 0..<lhs.count {
        let a = lhs[i]
        let b = rhs[i]
        if !a.isFinite || !b.isFinite {
            finite = false
        }
        let error = abs(a - b)
        if error > maximum || index == -1 {
            maximum = error
            index = i
        }
    }
    return (maximum, index, finite)
}

func median(_ values: [Double]) -> Double {
    let sorted = values.sorted()
    let n = sorted.count
    return n % 2 == 1 ? sorted[n / 2] : (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
}

func microseconds(_ ms: Double) -> Double { ms * 1000.0 }

// ---------------------------------------------------------------------------
// Warm-ups (not timed)
// ---------------------------------------------------------------------------
let gpuWarmup = runGPUOnce()
guard gpuWarmup.status == "completed" else {
    fail("GPU warm-up failed: \(gpuWarmup.status)")
}
let warmupCount = min(count, 1 << 18)
let warmupInput = Array(input.prefix(warmupCount))
_ = runCPUSingle(input: warmupInput, iterations: min(iterations, 4))

// ---------------------------------------------------------------------------
// Timed trials
// ---------------------------------------------------------------------------
var gpuWallMs: [Double] = []
var gpuInternalMs: [Double] = []
for _ in 0..<config.trials {
    let result = runGPUOnce()
    guard result.status == "completed" else {
        fail("GPU trial failed: \(result.status)")
    }
    gpuWallMs.append(result.wallMs)
    if let internalMs = result.gpuMs { gpuInternalMs.append(internalMs) }
}
let gpuResult = gpuOutput()

var cpuSingleMs: [Double] = []
var cpuSingleResult: [Float] = []
for _ in 0..<config.trials {
    let start = DispatchTime.now().uptimeNanoseconds
    cpuSingleResult = runCPUSingle(input: input, iterations: iterations)
    cpuSingleMs.append(elapsedSeconds(since: start) * 1000.0)
}

var cpuThreadsMs: [Double] = []
var cpuThreadsResult: [Float] = []
for _ in 0..<config.trials {
    let start = DispatchTime.now().uptimeNanoseconds
    cpuThreadsResult = runCPUMultithread(input: input, iterations: iterations, threads: config.threads)
    cpuThreadsMs.append(elapsedSeconds(since: start) * 1000.0)
}

let singleError = maxAbsError(cpuSingleResult, gpuResult)
let threadsError = maxAbsError(cpuThreadsResult, gpuResult)

// A deterministic aggregate makes an accidental all-zero or truncated output
// visible in the report. Element-wise error is the primary correctness check.
func checksum(_ values: [Float]) -> Double {
    var sum = 0.0
    for value in values { sum += Double(value) }
    return sum / Double(values.count)
}
let cpuMean = checksum(cpuSingleResult)
let gpuMean = checksum(gpuResult)
let threadsMean = checksum(cpuThreadsResult)

let gpuMedianWall = median(gpuWallMs)
let gpuMedianInternal = gpuInternalMs.isEmpty ? nil : median(gpuInternalMs)
let singleMedian = median(cpuSingleMs)
let threadsMedian = median(cpuThreadsMs)

let report: [String: Any] = [
    "schema": 1,
    "benchmark": "metal_compute_bench",
    "started_utc": ISO8601DateFormatter().string(from: Date()),
    "host": [
        "cpu": sysctlString("machdep.cpu.brand_string") ?? "unknown",
        "model": sysctlString("hw.model") ?? "unknown",
        "logical_cpus": sysctlInt("hw.logicalcpu") ?? ProcessInfo.processInfo.activeProcessorCount,
        "os": ProcessInfo.processInfo.operatingSystemVersionString,
    ],
    "metal_device": [
        "name": device.name,
        "registry_id": device.registryID,
        "has_unified_memory": device.hasUnifiedMemory,
        "recommended_max_working_set_bytes": device.recommendedMaxWorkingSetSize,
        "max_threads_per_threadgroup": pipeline.maxTotalThreadsPerThreadgroup,
    ],
    "workload": [
        "elements": count,
        "iterations": Int(iterations),
        "trials": config.trials,
        "cpu_threads_for_parallel_reference": config.threads,
        "bytes_per_float": MemoryLayout<Float>.stride,
        "input_bytes": byteCount,
        "operation": "x <- 0.55*sin(1.37*x+0.19) + 0.45*cos(0.73*x-0.31) + 0.0001",
        "threadgroup_width": threadgroupWidth,
        "threadgroups": (count + threadgroupWidth - 1) / threadgroupWidth,
    ],
    "timing_ms": [
        "gpu_wall": gpuWallMs,
        "gpu_internal_command_buffer": gpuInternalMs,
        "gpu_wall_median": gpuMedianWall,
        "gpu_internal_median": gpuMedianInternal as Any,
        "cpu_single_wall": cpuSingleMs,
        "cpu_single_wall_median": singleMedian,
        "cpu_allthreads_wall": cpuThreadsMs,
        "cpu_allthreads_wall_median": threadsMedian,
    ],
    "speedup": [
        "gpu_vs_cpu_single_by_wall_median": singleMedian / gpuMedianWall,
        "gpu_vs_cpu_allthreads_by_wall_median": threadsMedian / gpuMedianWall,
        "definition": "CPU median wall time / GPU median wall time; GPU wall time includes command submission and waiting for completion. Larger is faster.",
    ],
    "correctness": [
        "element_count": count,
        "gpu_output_mean": gpuMean,
        "cpu_single_output_mean": cpuMean,
        "cpu_allthreads_output_mean": threadsMean,
        "gpu_vs_cpu_single_max_abs_error": Double(singleError.maxAbs),
        "gpu_vs_cpu_allthreads_max_abs_error": Double(threadsError.maxAbs),
        "max_abs_error_index_vs_cpu_single": singleError.maxAbsIndex,
        "all_finite": singleError.finite && threadsError.finite,
        "tolerance": 1e-4,
        "passed": singleError.finite && threadsError.finite
            && singleError.maxAbs <= 1e-4 && threadsError.maxAbs <= 1e-4,
        "note": "GPU and CPU use different math libraries/rounding, so bitwise equality is not expected. Both run the identical recurrence and are compared element by element.",
    ],
    "notes": [
        "GPU kernel compiled from source at runtime by Metal; it does not read from the CPU output.",
        "CPU timings cover only the scalar/Dispatch compute loops; GPU wall timings cover submission through command-buffer completion, excluding buffer reset and output comparison.",
        "This benchmark tests only this transcendental-heavy scalar recurrence. It is not a general claim that every workload is N times faster on a GPU.",
    ],
]

do {
    let data = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    let outputURL = URL(fileURLWithPath: config.out).standardizedFileURL
    // Foundation's atomic writer is rejected in some sandboxed/restricted
    // launch contexts even when the workspace directory is writable. A plain
    // POSIX create/write works in those contexts and keeps the probe portable.
    let parent = outputURL.deletingLastPathComponent().path
    _ = mkdir(parent, 0o755)
    guard let file = fopen(outputURL.path, "wb") else {
        fail("cannot open \(outputURL.path) for writing: \(String(cString: strerror(errno)))")
    }
    let writeError: Bool = data.withUnsafeBytes { raw in
        guard let base = raw.baseAddress else { return false }
        return fwrite(base, 1, raw.count, file) != raw.count
    }
    let closeFailed = fclose(file) != 0
    if writeError || closeFailed {
        fail("cannot write JSON report: \(String(cString: strerror(errno)))")
    }
} catch {
    fail("cannot encode JSON report: \(error)")
}

print("""
metal_compute_bench: \(count) floats x \(iterations) iterations, \(config.trials) trials
  Metal device: \(device.name) (registryID \(device.registryID), unified memory: \(device.hasUnifiedMemory))
  GPU wall median: \(String(format: "%.3f", gpuMedianWall)) ms (GPU timestamp median: \(gpuMedianInternal.map { String(format: "%.3f", $0) } ?? "n/a") ms)
  CPU single median: \(String(format: "%.2f", singleMedian)) ms
  CPU \(config.threads) threads median: \(String(format: "%.2f", threadsMedian)) ms
  Speedup vs single: \(String(format: "%.1f", singleMedian / gpuMedianWall))x; vs all threads: \(String(format: "%.1f", threadsMedian / gpuMedianWall))x
  max abs error: single \(singleError.maxAbs), threads \(threadsError.maxAbs); finite: \(singleError.finite && threadsError.finite)
  report: \(config.out)
""")
if !(singleError.finite && threadsError.finite)
    || singleError.maxAbs > 1e-4 || threadsError.maxAbs > 1e-4 {
    FileHandle.standardError.write(Data("metal_compute_bench: correctness check failed\n".utf8))
    exit(1)
}
