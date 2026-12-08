import ApplePie
import Foundation

private enum SmokeFailure: Error {
    case check(String)
}

@main
struct SmokeApp {
    static func main() throws {
        let documents = try FileManager.default.url(
            for: .documentDirectory, in: .userDomainMask, appropriateFor: nil, create: true
        )
        let directory = documents.appendingPathComponent("applepie-swift-smoke", isDirectory: true)
        let runID = try String(contentsOf: directory.appendingPathComponent("run.txt"), encoding: .utf8)
        try runID.write(to: directory.appendingPathComponent("started.txt"), atomically: true, encoding: .utf8)
        var report: [String: Any] = ["run": runID, "abi": applepie_version()]
        do {
            report["checks"] = try verify(directory)
            report["status"] = "passed"
        } catch {
            report["status"] = "failed"
            report["error"] = String(describing: error)
        }
        let bytes = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
        try bytes.write(to: directory.appendingPathComponent("result.json"), options: .atomic)
    }

    private static func verify(_ directory: URL) throws -> [String] {
        let success = ApplePieRunner.run("def double(x: int) -> int:\n    return x + x\nprint('café', double(21))\n")
        try check(success.status == ApplePieStatus_Success && success.stdout == "café 42\n" && success.error.isEmpty,
                  "checked source with UTF-8 output")

        let rejected = ApplePieRunner.run("print('never')\nvalue: int = 'wrong'\n")
        try check(rejected.status == ApplePieStatus_AdmissionError && rejected.stdout.isEmpty &&
                  rejected.error.contains("<source>:2:") && rejected.error.contains("AP2010"),
                  "analysis error before execution")

        let runtime = ApplePieRunner.run("print('first')\nraise ValueError('broken')\n")
        try check(runtime.status == ApplePieStatus_RuntimeError && runtime.stdout == "first\n" &&
                  runtime.error.contains("ValueError: broken"), "partial output on runtime error")

        let limited = ApplePieRunner.run("while True:\n    print('bounded')\n")
        try check(limited.status == ApplePieStatus_LimitExceeded && !limited.stdout.isEmpty &&
                  limited.stdout.utf8.count <= 65536, "output limit")

        let entry = directory.appendingPathComponent("main.py")
        let module = directory.appendingPathComponent("support.py")
        try "print('entry')\nfrom support import answer\nprint(answer())\n"
            .write(to: entry, atomically: true, encoding: .utf8)
        try "print('support')\ndef answer() -> int:\n    return 42\n"
            .write(to: module, atomically: true, encoding: .utf8)
        let project = ApplePieRunner.runProject(entry: entry)
        try check(project.status == ApplePieStatus_Success && project.stdout == "entry\nsupport\n42\n",
                  "checked project imports: \(project.error)")
        return ["source", "admission", "runtime", "limit", "project"]
    }

    private static func check(_ condition: Bool, _ description: String) throws {
        if !condition { throw SmokeFailure.check(description) }
    }
}
