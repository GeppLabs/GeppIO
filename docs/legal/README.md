# Third-party notices

GeppIO is licensed under the Apache License 2.0 ([LICENSE](../../LICENSE)).

| Component | Use | Notice |
| --- | --- | --- |
| Heroicons v2.2.0 (24/outline), MIT | The icons embedded in GeppUI, with stroke width 1.8; GeppUI's repository holds them, and GeppIO's executable embeds them through GeppUI | [heroicons-LICENSE.txt](heroicons-LICENSE.txt) |
| QuickJS-NG 0.18.0, MIT | The JavaScript engine compiled into the plugin engine's module (`src/geppio-plugin-engine/module/engine.cwasm`) | [quickjs-ng-LICENSE.txt](quickjs-ng-LICENSE.txt) |
| rquickjs, rquickjs-core and rquickjs-sys 0.15.0, MIT | The engine's Rust binding and its WebAssembly shim, compiled into the same module | [rquickjs-LICENSE.txt](rquickjs-LICENSE.txt) |
| wasi-libc (the `libc.a` of the WASI SDK release 24, as rquickjs-sys 0.15.0 holds it), MIT (also offered under Apache-2.0 and Apache-2.0 WITH LLVM-exception) | The C library linked into the same module | [wasi-libc-LICENSE.txt](wasi-libc-LICENSE.txt); its parts: musl, MIT, [musl-COPYRIGHT.txt](musl-COPYRIGHT.txt); cloudlibc, BSD-2-Clause, [cloudlibc-LICENSE.txt](cloudlibc-LICENSE.txt); dlmalloc, CC0 (no notice) |
| wasmtime 48.0.11 and its crates (wasmtime-environ, the wasmtime-internal crates, pulley-interpreter, cranelift-entity, cranelift-bforest, cranelift-bitset, target-lexicon), Apache-2.0 WITH LLVM-exception | The WebAssembly runtime that runs the module, without a compiler: in the plugin engine's crate and its tests; not in the application until the application runs plugins | [wasmtime-LICENSE.txt](wasmtime-LICENSE.txt) |

The module also holds the Rust standard library and the engine binding's Rust dependencies, compiled for WebAssembly. The licences of the Rust dependencies are checked against the allowlist in `deny.toml`. Their notices must be collected here before any distribution of a built application.
