import ApplePie
import Foundation

struct ApplePieExecution {
    let status: ApplePieStatus
    let stdout: String
    let error: String
}

enum ApplePieRunner {
    static func run(_ source: String) -> ApplePieExecution {
        let result = Array(source.utf8).withUnsafeBufferPointer { bytes in
            applepie_run_checked(bytes.baseAddress, bytes.count)
        }
        return copyResult(result)
    }

    static func runProject(entry: URL, manifest: URL? = nil) -> ApplePieExecution {
        guard entry.isFileURL, manifest?.isFileURL ?? true else {
            return ApplePieExecution(
                status: ApplePieStatus_InvalidInput, stdout: "", error: "Expected file URLs"
            )
        }
        let entryBytes = Array(entry.path.utf8)
        let manifestBytes = Array((manifest?.path ?? "").utf8)
        let result = entryBytes.withUnsafeBufferPointer { entry in
            manifestBytes.withUnsafeBufferPointer { manifest in
                applepie_run_project(entry.baseAddress, entry.count, manifest.baseAddress, manifest.count)
            }
        }
        return copyResult(result)
    }

    private static func copyResult(_ result: OpaquePointer?) -> ApplePieExecution {
        guard let result else {
            return ApplePieExecution(
                status: ApplePieStatus_InternalError, stdout: "", error: "Missing ApplePie result"
            )
        }
        defer { applepie_result_free(result) }
        return ApplePieExecution(
            status: applepie_result_status(result),
            stdout: copyBytes(applepie_result_stdout(result)),
            error: copyBytes(applepie_result_error(result))
        )
    }

    private static func copyBytes(_ bytes: ApplePieBytes) -> String {
        guard let data = bytes.data, bytes.len > 0 else { return "" }
        return String(decoding: UnsafeBufferPointer(start: data, count: bytes.len), as: UTF8.self)
    }
}
