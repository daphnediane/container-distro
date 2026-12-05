/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

#[cfg(feature = "engine-apple-swift")]
use swift_rs::SwiftLinker;

#[cfg(feature = "engine-apple-swift")]
fn swift_runtime_library_paths() -> Vec<String> {
    let output = std::process::Command::new("swift")
        .arg("-print-target-info")
        .output()
        .expect("failed to run swift -print-target-info");
    assert!(output.status.success(), "swift -print-target-info failed");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let Some(start) = stdout.find("\"runtimeLibraryPaths\"") else {
        return Vec::new();
    };
    let rest = &stdout[start..];
    let Some(end) = rest.find(']') else {
        return Vec::new();
    };
    rest[..end]
        .lines()
        .filter_map(|line| {
            let line = line.trim().trim_end_matches(',');
            line.strip_prefix('"')
                .and_then(|l| l.strip_suffix('"'))
                .map(str::to_string)
        })
        .collect()
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(feature = "engine-apple-swift")]
    {
        SwiftLinker::new("15.0")
            .with_package("ContainerEngineBridge", "swift/ContainerEngineBridge")
            .link();
        // SwiftPM records these as linkerSettings on ContainerizationArchive
        // and CAuditToken, but a static archive consumed outside SwiftPM does
        // not carry that metadata through. Repeat the system libraries here.
        for library in ["z", "bz2", "lzma", "archive", "iconv", "bsm"] {
            println!("cargo:rustc-link-lib={library}");
        }
        for path in swift_runtime_library_paths() {
            println!("cargo:rustc-link-arg=-Wl,-rpath,{path}");
        }
    }
}
