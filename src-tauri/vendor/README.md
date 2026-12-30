# Vendored crates

## Tauri runtime ownership patch

`tauri-runtime-wry-2.11.4` is packaged from upstream revision
`5a882eccfda53a189ec076c79c4ad186f50db5ff`, retaining its MIT/Apache licenses.
The normalized Cargo manifest allows this crate to build outside the upstream
workspace. The remaining runtime crates stay pinned to that revision.

The source patch wraps `Context::main_thread` in an `Arc` and clones the atomic
stores extracted by the event handler. Tao's Linux
event-loop target contains an `Rc<RefCell<HashSet<WindowId>>>`; deriving Clone
over that target races its reference count when Tauri handles are cloned or
dropped concurrently. Sharing the whole main-thread context avoids cloning its
non-atomic internals. Native access still follows the existing main-thread
dispatch checks, and the event loop retains an owner through shutdown.

A second patch leaves out the version check of WebKitGTK at start. It would load the
engine in a Verenu that only sits in the tray (`src-tauri/src/system/lazy_webkit.rs`).

The original runtime aborts during the following display-dependent reproducer:

```sh
cargo run --manifest-path src-tauri/Cargo.toml --example runtime-handle-stress
```

It exercises 400,000 concurrent native handle clones and drops without opening
Verenu's database or calling providers. CI runs it under Xvfb. Remove this vendor
patch when the pinned upstream runtime provides equivalent ownership safety.

## transcribe-rs first-token patch

`transcribe-rs-0.3.11` is the crates.io release (upstream revision
`343768c100d566b135fbb7a2441e61fa8aa177f2`, MIT). Its examples, tests, samples,
and their manifest entries are left out.

The only source change is in `src/onnx/moonshine/streaming.rs`. It adds
`MoonshineStreamingParams::suppress_initial_eos`, off by default, which stops the
decoder from choosing end-of-text as its first token. Moonshine Tiny does that on
some speech, and the model's decode loop is private, so Verenu cannot do this
from outside. `src/local_stt/moonshine.rs` decides when to use it.

Remove this copy when a transcribe-rs release has an equivalent option.
