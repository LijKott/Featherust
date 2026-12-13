//! The Rust port of `weightless/tools/captain-vector/captain_vector.py`.
//!
//! Replace each `unimplemented!` with the port of the source function. Return `Err` where
//! the source throws or raises: the caller gets an error there too. After changing a
//! signature, run `rust-anything refresh` to regenerate the bindings. `rust-anything diff` checks
//! behavior against what the source recorded.

#![forbid(unsafe_code)]

/// Port of `glp_alphas` (`weightless/tools/captain-vector/captain_vector.py:878`).
///
/// `alpha` defaults to `None` in the source.
pub fn glp_alphas(
    meta: serde_json::Value,
    layer_ids: serde_json::Value,
    alpha: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let _ = (&meta, &layer_ids, &alpha);
    unimplemented!("port `glp_alphas` from weightless/tools/captain-vector/captain_vector.py")
}

/// Port of `inspect_gguf` (`weightless/tools/captain-vector/captain_vector.py:1226`).
///
/// `topk` defaults to `5` in the source.
pub fn inspect_gguf(path: serde_json::Value, topk: i64) -> Result<serde_json::Value, String> {
    let _ = (&path, &topk);
    unimplemented!("port `inspect_gguf` from weightless/tools/captain-vector/captain_vector.py")
}

/// Port of `format_inspect` (`weightless/tools/captain-vector/captain_vector.py:1327`).
pub fn format_inspect(rep: serde_json::Value) -> Result<serde_json::Value, String> {
    let _ = &rep;
    unimplemented!("port `format_inspect` from weightless/tools/captain-vector/captain_vector.py")
}

/// Port of `export_safetensors` (`weightless/tools/captain-vector/captain_vector.py:1381`).
pub fn export_safetensors(
    gguf_path: serde_json::Value,
    out_path: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let _ = (&gguf_path, &out_path);
    unimplemented!(
        "port `export_safetensors` from weightless/tools/captain-vector/captain_vector.py"
    )
}

/// Port of `audit_gguf` (`weightless/tools/captain-vector/captain_vector.py:1468`).
///
/// `expect_sha256` defaults to `None` in the source.
pub fn audit_gguf(
    path: serde_json::Value,
    expect_sha256: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let _ = (&path, &expect_sha256);
    unimplemented!("port `audit_gguf` from weightless/tools/captain-vector/captain_vector.py")
}

/// Port of `format_audit` (`weightless/tools/captain-vector/captain_vector.py:1763`).
pub fn format_audit(rep: serde_json::Value) -> Result<serde_json::Value, String> {
    let _ = &rep;
    unimplemented!("port `format_audit` from weightless/tools/captain-vector/captain_vector.py")
}
