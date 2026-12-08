# Embed ApplePie in Swift

Run `just staticlib` from the repository root and add
`target/applepie-universal/ApplePie.xcframework` to your iOS app target in Xcode.
Link it as a static library. The bundle contains an arm64 device slice and a
simulator slice for arm64 and x86_64. The build defaults to iOS 15.0.
The packaging command also writes `ApplePie.xcframework.zip` beside the bundle.
For distribution, build under a dedicated account and remap local source and
Cargo registry paths before packaging. For example, in a checkout whose paths
contain no spaces:

```sh
RUSTFLAGS="--remap-path-prefix=$PWD=/applepie --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo" just staticlib
```

Check the generated archives for local paths before uploading them.
[Apple's XCFramework documentation](https://developer.apple.com/documentation/xcode/creating-a-multi-platform-binary-framework-bundle)

Add [ApplePieRunner.swift](ApplePieRunner.swift) to your target. It copies the
result strings into Swift and releases the native result.

```swift
import ApplePie

let result = ApplePieRunner.run("print('Hello from ApplePie')\n")
if result.status == ApplePieStatus_Success {
    print(result.stdout)
} else {
    print(result.error)
}
```

Use `ApplePieRunner.runProject(entry:manifest:)` for an entry file and its local
imports. Pass file URLs the app can read. Omitting the manifest lets ApplePie
discover the nearest `applepie.toml`. Project admission verifies imported
implementations before any user code executes.

The calls are synchronous. Each starts a fresh interpreter and applies a
10-million-instruction limit and a 64 KiB captured-output limit. App code can
run the call off the main thread and present the status, output, and error
when it returns.

C callers include `applepie.h` and call `applepie_run_checked` or
`applepie_run_project` with UTF-8 pointer and length pairs. Copy result
buffers before calling `applepie_result_free`; their lengths exclude any
terminator and embedded zero bytes are preserved.

Run `just swift-check` to build and run the example against the packaged
framework. It links Swift for the device and both simulator architectures,
runs on the host's simulator architecture, and writes a report to
`target/applepie-universal/swift-smoke.json`.
