import Foundation

private func command(_ executable: String, _ arguments: [String]) throws -> String {
    let process = Process()
    let pipe = Pipe()
    process.executableURL = URL(fileURLWithPath: executable)
    process.arguments = arguments
    process.standardOutput = pipe
    try process.run()
    let output = pipe.fileHandleForReading.readDataToEndOfFile()
    process.waitUntilExit()
    guard process.terminationStatus == 0 else {
        throw Failure("\(executable) \(arguments.first ?? "") failed (\(process.terminationStatus))")
    }
    return String(decoding: output, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
}

signal(SIGPIPE, SIG_IGN)

do {
    let args = CommandLine.arguments
    if args.count == 4, args[1] == "matrix" {
        let config = try JSONDecoder().decode(Configuration.self, from: Data(contentsOf: URL(fileURLWithPath: args[2])))
        try Matrix(job: Benchmark(folder: URL(fileURLWithPath: args[3]), execute: command)).run(config)
    } else if (5...6).contains(args.count), args[1] == "measure" {
        let job = Benchmark(folder: URL(fileURLWithPath: args[4]), execute: command)
        try job.run(runtime: args[2], app: URL(fileURLWithPath: args[3]), meter: args.count == 6 ? args[5] : nil)
    } else if args.count == 3, args[1] == "recover" {
        try Benchmark(folder: URL(fileURLWithPath: args[2]), execute: command).recover()
    } else {
        throw Failure("Usage: studio-host measure RUNTIME APP NEW_DIRECTORY [SIMSLIM_PATH] | matrix CONFIG NEW_DIRECTORY | recover DIRECTORY")
    }
} catch {
    FileHandle.standardError.write(Data("studio-host: \(error)\n".utf8))
    exit(1)
}
