//! UniFFI's bindings generator, built against this workspace's UniFFI.
//!
//! `cargo run -p uniffi-bindgen -- generate --library <libsquintly_ffi> --language kotlin --out-dir <dir>`

fn main() {
    uniffi::uniffi_bindgen_main()
}
