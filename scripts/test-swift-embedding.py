#!/usr/bin/env python3
"""Build and run the example against the released XCFramework layout."""

import json
from pathlib import Path
import platform
import plistlib
import tempfile
import uuid

from functional import ROOT, command, fail, launch_app, sim_env, wait_for_file


def find_slices(artifact: Path) -> dict[str, tuple[Path, Path]]:
    metadata = plistlib.loads((artifact / "Info.plist").read_bytes())
    slices = {}
    for library in metadata["AvailableLibraries"]:
        architectures = set(library["SupportedArchitectures"])
        variant = library.get("SupportedPlatformVariant", "device")
        if library["SupportedPlatform"] != "ios" or variant in slices:
            fail(f"unexpected XCFramework slice: {library}")
        if (variant, architectures) not in [
            ("device", {"arm64"}), ("simulator", {"arm64", "x86_64"})
        ]:
            fail(f"wrong XCFramework architectures: {library}")
        folder = artifact / library["LibraryIdentifier"]
        slices[variant] = (folder / library["LibraryPath"], folder / library["HeadersPath"])
    if set(slices) != {"device", "simulator"}:
        fail("expected both iOS platform variants")
    return slices


def build_example(slices, folder: Path, env: dict[str, str], bundle: str) -> Path:
    source = ROOT / "examples/swift-embedding"
    app = folder / "ApplePieSmoke.app"
    app.mkdir()
    manifest = plistlib.loads((source / "Info.plist").read_bytes())
    manifest["CFBundleIdentifier"] = bundle
    minimum = env.get("IPHONEOS_DEPLOYMENT_TARGET", "15.0")
    manifest["MinimumOSVersion"] = minimum
    (app / "Info.plist").write_bytes(plistlib.dumps(manifest))

    native = {"arm64": "arm64", "x86_64": "x86_64"}[platform.machine()]
    for variant, sdk, arch in [
        ("device", "iphoneos", "arm64"),
        ("simulator", "iphonesimulator", "arm64"),
        ("simulator", "iphonesimulator", "x86_64"),
    ]:
        target = f"{arch}-apple-ios{minimum}" + ("-simulator" if variant == "simulator" else "")
        output = app / "ApplePieSmoke" if variant == "simulator" and arch == native else folder / target
        library, headers = slices[variant]
        sdk_root = command(["xcrun", "--sdk", sdk, "--show-sdk-path"], env=env).stdout.strip()
        command([
            "xcrun", "--sdk", sdk, "swiftc", "-target", target, "-sdk", sdk_root,
            "-module-name", "ApplePieSmoke", "-I", str(headers),
            str(source / "ApplePieRunner.swift"), str(source / "SmokeApp.swift"),
            str(library), "-o", str(output),
        ], env=env, timeout=120)
        print(f"Swift app linked for {target}", flush=True)
    return app


def run_example(app: Path, env: dict[str, str], bundle: str, run_id: str) -> dict:
    def sim(*args: str, timeout: float = 30) -> str:
        return command(["xcrun", "simctl", *args], env=env, timeout=timeout).stdout.strip()

    groups = json.loads(sim("list", "devices", "available", "--json"))["devices"]
    devices = [(runtime, device) for runtime, group in groups.items() for device in group]
    supplied = env.get("APPLEPIE_SIMULATOR_UDID")
    if supplied:
        selected = next((item for item in devices if item[1]["udid"] == supplied), None)
        if selected is None:
            fail("selected simulator is not available")
        runtime, device = selected
        udid = supplied
    else:
        phones = [(r, d) for r, d in devices if "iPhone" in d["deviceTypeIdentifier"]]
        if not phones:
            fail("no available iPhone simulator runtime")
        runtime, device = max(phones, key=lambda item: item[0])
        udid = sim("create", f"ApplePie Swift {run_id[:8]}", device["deviceTypeIdentifier"], runtime)

    booted = not supplied or device["state"] != "Booted"
    installed = False
    try:
        if booted:
            sim("boot", udid)
            sim("bootstatus", udid, "-b", timeout=120)
        sim("install", udid, str(app), timeout=120)
        installed = True
        container = Path(sim("get_app_container", udid, bundle, "data"))
        folder = container / "Documents" / "applepie-swift-smoke"
        folder.mkdir(parents=True, exist_ok=True)
        (folder / "run.txt").write_text(run_id)
        launch_app(env, udid, bundle, folder, "swift-embedding", run_id)
        report = json.loads(wait_for_file(folder / "result.json", 30, "Swift smoke result").read_text())
        if report.get("run") != run_id or report.get("status") != "passed":
            fail(f"Swift embedding smoke test failed: {report}")
        if report.get("checks") != ["source", "admission", "runtime", "limit", "project"]:
            fail(f"incomplete Swift validation report: {report}")
        return {**report, "simulator_runtime": runtime}
    finally:
        if installed:
            sim("uninstall", udid, bundle)
        if booted:
            sim("shutdown", udid)
        if not supplied:
            sim("delete", udid)


def main() -> None:
    artifact = ROOT / "target/applepie-universal/ApplePie.xcframework"
    slices = find_slices(artifact)
    env = sim_env()
    run_id = uuid.uuid4().hex
    bundle = f"org.applepie.swiftsmoke.r{run_id[:12]}"
    with tempfile.TemporaryDirectory(prefix="applepie-swift-smoke-") as scratch:
        app = build_example(slices, Path(scratch), env, bundle)
        report = run_example(app, env, bundle, run_id)
    output = artifact.parent / "swift-smoke.json"
    output.write_text(json.dumps(report, indent=2) + "\n")
    print(f"Swift embedding checks passed. Report: {output}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError) as error:
        raise SystemExit(f"swift-embedding: {error}") from error
