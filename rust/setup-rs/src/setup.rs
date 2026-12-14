//! Port of weightless/setup.py, function by function in the original's order.
//!
//! Full-chain setup for weightless: pick a lane, fill in the site values, generate
//! the gitignored env file from the shipped example, validate the steering patch,
//! deploy over ssh (confirm-gated), configure agent clients and run the endpoint
//! smoke tests; `serve <lane>` is the non-interactive lane switch.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine;
use indexmap::IndexMap;
use pycompat::json::PyJson;
use regex::{NoExpand, Regex};
use serde_json::Value;

use crate::pyrt::{self, PyExc, PyResult, clen, join, print, sv};
use crate::tui::TuiIO;

pub type Values = IndexMap<String, String>;
pub type Env = IndexMap<String, String>;

/// A regex from a pattern built in this file.
fn rx(p: &str) -> Regex {
    // INFALLIBLE: every pattern is a literal of this file or built with regex::escape.
    Regex::new(p).expect("valid pattern")
}

pub struct Globals {
    pub here: String,
    pub omp_models: String,
    pub omp_config: String,
    pub hermes_config: String,
    pub demo: bool,
    pub user_default: String,
}

static GLOBALS: OnceLock<Globals> = OnceLock::new();

/// Module-level constants (HERE, OMP_MODELS, ..., DEMO), computed at import.
pub fn g() -> &'static Globals {
    GLOBALS.get_or_init(|| Globals {
        here: pyrt::abspath(&pycompat::root().to_string_lossy()),
        omp_models: pyrt::expanduser("~/.omp/agent/models.yml"),
        omp_config: pyrt::expanduser("~/.omp/agent/config.yml"),
        hermes_config: pyrt::expanduser("~/.hermes/config.yaml"),
        demo: pyrt::env("DEMO").as_deref() == Some("1")
            || pyrt::env("DEMO_MODE").as_deref() == Some("1"),
        user_default: pyrt::env_or("USER", ""),
    })
}

pub const HERMES_MARKER: &str = "# weightless lane models (--model):";
pub const DEFAULT_BASE: &str = "http://localhost:8888/v1";
pub const DEFAULT_MODEL: &str = "deepseek-v4-flash-dspark";
pub const PROVIDER: &str = "weightless";

pub const LOGO: [&str; 12] = [
    "      ▄▄▄    ",
    "    ▄██████  ",
    "   ▄███▀████ ",
    "  ▄███▀ ▄████",
    "  ███▀ ▄███▀ ",
    " ▄██▀ ▄███▀  ",
    " ██▀ ▄███▀   ",
    " ██ ▄███▀    ",
    " █▌▄███▀     ",
    " ████▀▀      ",
    " ▀█▀         ",
    "  ▀          ",
];

pub const LOGO_RAMP: [i16; 13] = [170, 134, 134, 135, 135, 135, 99, 99, 105, 69, 75, 74, 80];

const BRAND_STOPS: [(f64, (f64, f64, f64)); 3] = [
    (0.0, (198.0, 102.0, 216.0)),
    (0.5, (155.0, 77.0, 255.0)),
    (1.0, (90.0, 216.0, 230.0)),
];

fn _lerp_rgb(pos: f64) -> (i64, i64, i64) {
    for w in BRAND_STOPS.windows(2) {
        let ((p0, c0), (p1, c1)) = (w[0], w[1]);
        if p0 <= pos && pos <= p1 {
            let f = (pos - p0) / (p1 - p0);
            let r = |a: f64, b: f64| pycompat::fmt::round_half_even(a + (b - a) * f, 0) as i64;
            return (r(c0.0, c1.0), r(c0.1, c1.1), r(c0.2, c1.2));
        }
    }
    let c = BRAND_STOPS[2].1;
    (c.0 as i64, c.1 as i64, c.2 as i64)
}

fn logo_truecolor() -> Vec<String> {
    let n = clen(LOGO[0]);
    (0..n)
        .map(|i| {
            let (r, g, b) = _lerp_rgb(i as f64 / (n - 1) as f64);
            format!("\x1b[38;2;{r};{g};{b}m")
        })
        .collect()
}

pub const ANSI_RESET: &str = "\x1b[0m";

/// One serving lane (setup.py's LANES dicts; absent keys are `None`).
#[derive(Default)]
pub struct Lane {
    pub name: &'static str,
    pub example: &'static str,
    pub target: &'static str,
    pub steer_key: &'static str,
    pub steer_hook: Option<&'static str>,
    pub structure_test: Option<&'static str>,
    pub vector_repo: Option<&'static str>,
    pub model_repo: Option<&'static str>,
    pub docker_image: Option<&'static str>,
    pub image_key: Option<&'static str>,
    pub steer_modes: Option<&'static [(&'static str, &'static str)]>,
    pub nodes: Option<i64>,
    pub remote_dir: Option<&'static str>,
    pub recipe_files: Option<&'static [&'static str]>,
    pub start_script: Option<&'static str>,
    pub hotfix: Option<&'static str>,
    pub extra_patches: Option<&'static [&'static str]>,
    pub watch_key: Option<&'static str>,
    pub port: Option<i64>,
    pub steering_supported: Option<bool>,
    pub local_image: Option<bool>,
    pub blocked: Option<&'static str>,
    pub blocked_doc: Option<&'static str>,
}

/// `lane[key]` for an optional key: KeyError when the lane lacks it.
fn req<T: Copy>(v: Option<T>, key: &str) -> PyResult<T> {
    v.ok_or_else(|| PyExc::key_error(key))
}

impl Lane {
    fn nodes(&self) -> i64 {
        self.nodes.unwrap_or(1)
    }
}

pub fn lanes() -> &'static [Lane] {
    static LANES: OnceLock<Vec<Lane>> = OnceLock::new();
    LANES.get_or_init(|| {
        vec![
            Lane {
                name: "DSV4 TP=2 serving — 2x DGX Spark, Anemll recipe",
                example: "lanes/anemll/.env.dsv4.example",
                target: "lanes/anemll/.env.dsv4",
                steer_key: "WEIGHTLESS_STEER_PATH",
                steer_hook: Some("ffn_out_pre_residual"),
                structure_test: Some("tests/structure/test-dsv4-hotfix-structure.py"),
                vector_repo: Some("msuiche/DeepSeek-V4-Flash-0731-abliterated-cyber-GLP-29"),
                model_repo: Some("deepseek-ai/DeepSeek-V4-Flash-0731"),
                docker_image: Some("ghcr.io/anemll/dspark-vllm-gx10:0.1.1"),
                image_key: Some("DSPARK_VLLM_IMAGE"),
                nodes: Some(2),
                remote_dir: Some("dspark-miaai"),
                recipe_files: Some(&[".env.dsv4", "docker-compose.dsv4.yml", "start-deepseek-v4-flash-dspark.sh"]),
                start_script: Some("start-deepseek-v4-flash-dspark.sh"),
                hotfix: Some("hotfix-dsv4-steering-projective.py"),
                watch_key: Some("dsv4"),
                port: Some(8888),
                ..Default::default()
            },
            Lane {
                name: "Qwen TP=1 serving — single DGX Spark",
                example: "lanes/qwen/.env.qwen.example",
                target: "lanes/qwen/.env.qwen",
                steer_key: "WEIGHTLESS_STEER_PATH",
                structure_test: Some("tests/structure/test-qwen-steering-structure.py"),
                vector_repo: Some("msuiche/Qwen3.8-27B-abliterated-cyber-GLP-49"),
                model_repo: Some("unsloth/Qwen3.8-27B-NVFP4"),
                docker_image: Some("ghcr.io/drowzeys/keys-vllm-027-gb10-qwen38:mtp3-20260813"),
                image_key: Some("QWEN_IMAGE"),
                steer_modes: Some(&[
                    ("gguf", "gguf — hotfix-patched vLLM, fail-closed (default, validated)"),
                    ("lora", "lora — stock vLLM --enable-lora, no patch (validated)"),
                ]),
                port: Some(8078),
                ..Default::default()
            },
            Lane {
                name: "Qwen3.8-Flash-Next TP=2 serving — 2x DGX Spark, day-0 image",
                example: "lanes/qwen38fn/.env.qwen38fn.example",
                target: "lanes/qwen38fn/.env.qwen38fn",
                steer_key: "WEIGHTLESS_STEER_PATH",
                structure_test: Some("tests/structure/test-qwen38fn-steering-structure.py"),
                vector_repo: Some("msuiche/Qwen3.8-Flash-Next-abliterated-cyber-GLP-47"),
                model_repo: Some("RadixArk/Qwen3.8-Flash-Next-NVFP4"),
                docker_image: Some("vllm/vllm-openai:qwen38-flash-next"),
                image_key: Some("QWEN38FN_IMAGE"),
                nodes: Some(2),
                remote_dir: Some("dspark-qwen38fn"),
                recipe_files: Some(&[".env.qwen38fn", "start-qwen38-flash-next-dspark.sh"]),
                start_script: Some("start-qwen38-flash-next-dspark.sh"),
                hotfix: Some("hotfix-qwen38fn-steering-projective.py"),
                extra_patches: Some(&["patch-qwen38fn-ple-fp8-nvfp4.py"]),
                port: Some(8079),
                ..Default::default()
            },
            Lane {
                name: "GLM-5.3-Flash TP=4 serving — 4x DGX Spark, day-0 image",
                example: "lanes/glm53/.env.glm53.example",
                target: "lanes/glm53/.env.glm53",
                steer_key: "WEIGHTLESS_STEER_PATH",
                structure_test: Some("tests/structure/test-glm53-steering-structure.py"),
                vector_repo: Some("msuiche/GLM-5.3-Flash-abliterated-cyber-GLP-44"),
                model_repo: Some("RedHatAI/GLM-5.3-Flash-NVFP4"),
                docker_image: Some("radixark/vllm-glm53-flash:sm121-v8"),
                image_key: Some("GLM53_IMAGE"),
                nodes: Some(4),
                remote_dir: Some("dspark-glm53"),
                recipe_files: Some(&[".env.glm53", "start-glm53-flash-dspark.sh"]),
                start_script: Some("start-glm53-flash-dspark.sh"),
                hotfix: Some("hotfix-glm53-steering-projective.py"),
                extra_patches: Some(&["vendor/sparse_attn_indexer_kpool_sm121.py"]),
                port: Some(8080),
                ..Default::default()
            },
            Lane {
                name: "Inkling-Small TP=2 serving — 2x DGX Spark, day-0 vLLM v0.28.0",
                example: "lanes/inkling/.env.inkling.example",
                target: "lanes/inkling/.env.inkling",
                steer_key: "WEIGHTLESS_STEER_PATH",
                structure_test: Some("tests/structure/test-inkling-steering-structure.py"),
                vector_repo: Some("msuiche/Inkling-Small-abliterated-cyber-GLP-41"),
                model_repo: Some("thinkingmachines/Inkling-Small-NVFP4"),
                docker_image: Some("vllm/vllm-openai:v0.28.0"),
                image_key: Some("INKLING_IMAGE"),
                nodes: Some(2),
                remote_dir: Some("dspark-inkling"),
                recipe_files: Some(&[
                    ".env.inkling",
                    "start-inkling-sm121.sh",
                    "files/fa4_rel_attention-sm121.py",
                    "files/inkling-model-gb10.py",
                    "files/inkling-model-gb10-steered.py",
                ]),
                start_script: Some("start-inkling-sm121.sh"),
                steering_supported: Some(true),
                hotfix: Some("hotfix-inkling-steering-projective.py"),
                extra_patches: Some(&["hotfix-inkling-gb10-load-reclaim.py", "hotfix-inkling-sm121-relattn.py"]),
                port: Some(8082),
                ..Default::default()
            },
            Lane {
                name: "GLM-5.3-Flash TP=2 serving — 2x DGX Spark, sm121-v8, 128K",
                example: "lanes/glm53tp2/.env.glm53tp2.example",
                target: "lanes/glm53tp2/.env.glm53tp2",
                steer_key: "WEIGHTLESS_STEER_PATH",
                structure_test: Some("tests/structure/test-glm53-steering-structure.py"),
                vector_repo: Some("msuiche/GLM-5.3-Flash-abliterated-cyber-GLP-44"),
                model_repo: Some("RedHatAI/GLM-5.3-Flash-NVFP4"),
                docker_image: Some("ghcr.io/tonyd2wild/vllm-glm53-flash:sm121-v8"),
                image_key: Some("GLM53_IMAGE"),
                nodes: Some(2),
                remote_dir: Some("dspark-glm53tp2"),
                recipe_files: Some(&[".env.glm53tp2", "start-glm53-flash-tp2.sh"]),
                start_script: Some("start-glm53-flash-tp2.sh"),
                hotfix: Some("hotfix-glm53-steering-projective.py"),
                extra_patches: Some(&["vendor/sparse_attn_indexer_kpool_sm121.py"]),
                port: Some(8080),
                ..Default::default()
            },
            Lane {
                name: "Nemotron-3.5-Lightning TP=1 — single DGX Spark, NVFP4",
                example: "lanes/nemotron35/.env.nemotron35.example",
                target: "lanes/nemotron35/.env.nemotron35",
                steer_key: "WEIGHTLESS_GLP",
                vector_repo: Some("msuiche/Nemotron-3.5-Lightning-30B-A3B-abliterated-cyber-GLP-51-L1-51-a1.0"),
                nodes: Some(1),
                remote_dir: Some("nemotron35-glp"),
                recipe_files: Some(&[".env.nemotron35", "serve-nemotron35.sh"]),
                start_script: Some("serve-nemotron35.sh"),
                hotfix: Some("hotfix-nemotron35-steering-projective.py"),
                model_repo: Some("nvidia/NVIDIA-Nemotron-3.5-Lightning-30B-A3B-NVFP4"),
                docker_image: Some("vllm/vllm-openai:v0.28.0"),
                image_key: Some("NEMOTRON_IMAGE"),
                port: Some(8083),
                ..Default::default()
            },
            Lane {
                name: "Muse-Glimmer-30B NVFP4 TP=1 — single DGX Spark",
                example: "lanes/museglimmer/.env.museglimmer.example",
                target: "lanes/museglimmer/.env.museglimmer",
                steer_key: "WEIGHTLESS_GLP",
                steering_supported: Some(false),
                nodes: Some(1),
                remote_dir: Some("museglimmer"),
                recipe_files: Some(&[".env.museglimmer", "serve-museglimmer.sh"]),
                start_script: Some("serve-museglimmer.sh"),
                model_repo: Some("nvidia/Muse-Glimmer-30B-NVFP4"),
                docker_image: Some("vllm/vllm-openai:v0.28.0"),
                image_key: Some("MUSE_IMAGE"),
                port: Some(8084),
                ..Default::default()
            },
            Lane {
                name: "[BLOCKED as wizard lane] DSV4.1-Flash — serve via `serve dsv41-exl3` (MiaAI EXL3 stack)",
                blocked: Some(
                    "vLLM #56201 (dsv41-feat) is unmerged — no native recipe lane; serve via `serve dsv41-exl3` (MiaAI EXL3 2.9bpw, rig-validated)",
                ),
                blocked_doc: Some("lanes/dsv41/README.md"),
                example: "lanes/dsv41/.env.dsv41.example",
                target: "lanes/dsv41/.env.dsv41",
                steer_key: "WEIGHTLESS_STEER_PATH",
                steer_hook: Some("residual_stream_post_layer"),
                vector_repo: Some("msuiche/DeepSeek-V4.1-Flash-abliterated-cyber-GLP-39-L1-39-a0.5"),
                model_repo: Some("deepseek-ai/DeepSeek-V4.1-Flash"),
                port: Some(8889),
                ..Default::default()
            },
            Lane {
                name: "DSV4-Vision-Exp TP=2 serving — 2x DGX Spark, Anemll recipe",
                example: "lanes/anemll/.env.dsv4vx.example",
                target: "lanes/anemll/.env.dsv4vx",
                steer_key: "WEIGHTLESS_STEER_PATH",
                steer_hook: Some("ffn_out_pre_residual"),
                structure_test: Some("tests/structure/test-dsv4-hotfix-structure.py"),
                vector_repo: Some("msuiche/DeepSeek-V4-Flash-Vision-Exp-abliterated-cyber-GLP-29"),
                model_repo: Some("deepseek-ai/DeepSeek-V4-Flash-Vision-Exp"),
                docker_image: Some("ghcr.io/anemll/dspark-vllm-gx10:0.1.1"),
                image_key: Some("DSPARK_VLLM_IMAGE"),
                nodes: Some(2),
                remote_dir: Some("dspark-visionexp"),
                recipe_files: Some(&[".env.dsv4vx", "docker-compose.dsv4.yml", "start-deepseek-v4-flash-visionexp-dspark.sh"]),
                start_script: Some("start-deepseek-v4-flash-visionexp-dspark.sh"),
                hotfix: Some("hotfix-dsv4-steering-projective.py"),
                port: Some(8888),
                ..Default::default()
            },
            Lane {
                name: "DSV4-Vision-Exp VL TP=2 serving — 2x DGX Spark, day-0 VL image (k2-topk512)",
                example: "lanes/dsv4vl/.env.dsv4vl.example",
                target: "lanes/dsv4vl/.env.dsv4vl",
                steer_key: "WEIGHTLESS_STEER_PATH",
                steer_hook: Some("ffn_out_pre_residual"),
                structure_test: Some("tests/structure/test-dsv4vl-hotfix-structure.py"),
                vector_repo: Some("msuiche/DeepSeek-V4-Flash-Vision-Exp-abliterated-cyber-GLP-29"),
                model_repo: Some("deepseek-ai/DeepSeek-V4-Flash-Vision-Exp"),
                docker_image: Some("vllm-upstream-vision:k2-topk512"),
                local_image: Some(true),
                image_key: Some("DSV4VL_IMAGE"),
                nodes: Some(2),
                remote_dir: Some("dspark-dsv4vl"),
                recipe_files: Some(&[".env.dsv4vl", "docker-compose.dsv4vl.yml", "start-dsv4-vl-dspark.sh"]),
                start_script: Some("start-dsv4-vl-dspark.sh"),
                hotfix: Some("hotfix-dsv4vl-steering-projective.py"),
                watch_key: Some("dsv4vl"),
                port: Some(8888),
                ..Default::default()
            },
        ]
    })
}

/// PLACEHOLDER_HINTS: placeholder -> (prompt, default).
fn placeholder_hint(p: &str) -> Option<(&'static str, String)> {
    Some(match p {
        "head-ip" => ("Head node IP or hostname", String::new()),
        "worker-ip" => ("Worker node IP or hostname", String::new()),
        "worker2-ip" => ("Worker 2 node IP or hostname", String::new()),
        "worker3-ip" => ("Worker 3 node IP or hostname", String::new()),
        "worker-fabric-ip" => (
            "Worker fabric IP (used inside containers — literal IP, never .local)",
            String::new(),
        ),
        "user" => ("Remote username on the node(s)", g().user_default.clone()),
        _ => return None,
    })
}

// ---------------------------------------------------------------- IO adapters (interface)

/// What setup.py's chains ask of CliIO / TuiIO.
pub trait Io {
    fn info(&mut self, msg: &str);
    fn header(&mut self, msg: &str);
    fn ok(&mut self, msg: &str);
    fn warn(&mut self, msg: &str);
    fn err(&mut self, msg: &str);
    fn begin(&mut self, msg: &str);
    fn end(&mut self, msg: &str, kind: &str);
    fn text(&mut self, prompt: &str, default: &str) -> PyResult<String>;
    fn confirm(&mut self, prompt: &str, default: bool) -> PyResult<bool>;
    /// `menu(title, items, idle=..., preselect=...)`; `idle` stands for
    /// `getattr(io, "animate_logo", None)`.
    fn menu(
        &mut self,
        title: &str,
        items: &[String],
        idle: bool,
        preselect: usize,
    ) -> PyResult<usize>;
    /// `getattr(io, "color", False)`
    fn color(&self) -> bool;
    /// CliIO._c
    fn c(&self, kind: &str, msg: &str) -> String;
    /// `isinstance(io, TuiIO)`
    fn as_tui(&mut self) -> Option<&mut TuiIO> {
        None
    }
}

// ---------------------------------------------------------------- core logic

fn env_pairs(text: &str, pattern: &str) -> Env {
    let mut env = Env::new();
    for c in rx(pattern).captures_iter(text) {
        env.insert(c[1].to_string(), c[2].to_string());
    }
    env
}

/// `dict(re.findall(r"(?m)^([A-Z_]+)=(\S+)", text))`
fn env_dict(text: &str) -> Env {
    env_pairs(text, r"(?m)^([A-Z_]+)=(\S+)")
}

fn get<'a>(m: &'a Env, k: &str) -> Option<&'a str> {
    m.get(k).map(|s| s.as_str())
}

/// `m.get(k) or default`-style truthiness: present and non-empty.
fn truthy<'a>(m: &'a Env, k: &str) -> Option<&'a str> {
    m.get(k).map(|s| s.as_str()).filter(|s| !s.is_empty())
}

pub fn omp_provider_base() -> PyResult<Option<String>> {
    let path = &g().omp_models;
    if !pyrt::exists(path) {
        return Ok(None);
    }
    let text = pyrt::read_text(path).map_err(|e| {
        e.frame(setup_frame(
            338,
            "omp_provider_base",
            "    text = f.read()\n",
        ))
    })?;
    let body = match yaml_block(&text, "providers", 0) {
        Some((s, e)) => text[s..e].to_string(),
        None => String::new(),
    };
    let Some((s, e)) = yaml_block(&body, PROVIDER, 2) else {
        return Ok(None);
    };
    let m = rx(r"(?m)^ +baseUrl: +(\S+)").captures(&body[s..e]);
    Ok(m.map(|c| c[1].trim_matches(['"', '\'']).to_string()))
}

pub fn default_base() -> PyResult<String> {
    Ok(omp_provider_base()
        .map_err(|e| {
            e.frame(setup_frame(
                348,
                "default_base",
                "    return omp_provider_base() or DEFAULT_BASE\n           ~~~~~~~~~~~~~~~~~^^\n",
            ))
        })?
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| DEFAULT_BASE.to_string()))
}

pub fn detect_state() -> PyResult<Vec<String>> {
    if g().demo {
        return Ok(vec![
            "DSV4 TP=2 serving: head node-a.local, worker node-b.local, port 8888".into(),
            "  ↳ steering on (α=4.0, 29 layers) — …cyber-GLP-29-L10-38-a4.gguf".into(),
            "Qwen TP=1 serving: not configured".into(),
            format!("omp provider '{PROVIDER}': installed (http://node-a.local:8888/v1)"),
            format!("hermes: configured (model {DEFAULT_MODEL})"),
        ]);
    }
    let mut lines = Vec::new();
    for lane in lanes() {
        let path = join(&g().here, lane.target);
        let label = lane.name.split(" — ").next().unwrap_or("");
        if !pyrt::exists(&path) {
            lines.push(format!("{label}: not configured"));
            continue;
        }
        let env = env_dict(&pyrt::read_text(&path)?);
        let mut bits: Vec<String> = Vec::new();
        if let Some(v) = truthy(&env, "MASTER_ADDR") {
            bits.push(format!("head {v}"));
        }
        if let Some(v) = truthy(&env, "WORKER_HOST") {
            bits.push(format!("worker {v}"));
        }
        if let Some(v) = truthy(&env, "MODELS") {
            bits.push(v.to_string());
        }
        if let Some(v) = truthy(&env, "VLLM_PORT") {
            bits.push(format!("port {v}"));
        }
        if let Some(v) = truthy(&env, "STEER_MODE") {
            bits.push(format!("steer={v}"));
        }
        let steer = get(&env, lane.steer_key).unwrap_or("");
        let mut steer_line = None;
        if !steer.is_empty() {
            let layers: Vec<&str> = get(&env, "WEIGHTLESS_STEER_LAYERS")
                .unwrap_or("")
                .split(',')
                .filter(|t| !pyrt::strip(t).is_empty())
                .collect();
            let alpha = truthy(&env, "WEIGHTLESS_STEER_ALPHA").unwrap_or("?");
            let n = if layers.is_empty() {
                String::new()
            } else {
                format!(", {} layers", layers.len())
            };
            steer_line = Some(format!("steering on (α={alpha}{n})"));
        } else if env.contains_key(lane.steer_key) {
            bits.push("steering off".into());
        }
        lines.push(format!(
            "{label}: {}",
            if bits.is_empty() {
                "configured".to_string()
            } else {
                bits.join(", ")
            }
        ));
        if let Some(sl) = steer_line {
            let mut fname = pyrt::basename(steer);
            if clen(&fname) > 44 {
                fname = format!("…{}", pyrt::csuffix(&fname, 43));
            }
            lines.push(format!("  ↳ {sl} — {fname}"));
        }
    }
    if pyrt::exists(&g().omp_models) {
        match omp_provider_base()? {
            Some(base) if !base.is_empty() => {
                lines.push(format!("omp provider '{PROVIDER}': installed ({base})"))
            }
            _ => lines.push(format!(
                "omp provider '{PROVIDER}': config exists, provider missing"
            )),
        }
    } else {
        lines.push(format!("omp provider '{PROVIDER}': not installed"));
    }
    let text = match pyrt::read_text(&g().hermes_config) {
        Ok(t) => t,
        Err(e) if e.is_oserror() => String::new(),
        Err(e) => return Err(e),
    };
    let model = yaml_block(&text, "model", 0).and_then(|(s, e)| {
        rx(r"(?m)^ +default: +([^\n]+)")
            .captures(&text[s..e])
            .map(|c| c[1].to_string())
    });
    if pyrt::splitlines(&text, false).contains(&HERMES_MARKER) {
        let value = match model {
            Some(m) => pyrt::strip(&m).trim_matches(['"', '\'']).to_string(),
            None => "?".into(),
        };
        lines.push(format!("hermes: configured (model {value})"));
    } else {
        lines.push("hermes: not installed".into());
    }
    Ok(lines)
}

/// `box(io, title, lines, border, title_kind)`
pub fn info_box(io: &mut dyn Io, title: &str, lines: &[String], border: &str, title_kind: &str) {
    if let Some(t) = io.as_tui() {
        t.tui_box(title, lines, border, title_kind);
        return;
    }
    let widest = lines
        .iter()
        .map(|l| clen(l))
        .max()
        .unwrap_or(0)
        .max(clen(title) + 2);
    let width = (widest + 2).min(72);
    let color = io.color();
    let b = |io: &dyn Io, s: &str| {
        if color {
            io.c(border, s)
        } else {
            s.to_string()
        }
    };
    let tt = if color {
        io.c(title_kind, title)
    } else {
        title.to_string()
    };
    let top = format!(
        "{}{tt}{}",
        b(io, "┌─ "),
        b(
            io,
            &format!(" {}┐", "─".repeat(width.saturating_sub(clen(title) + 4)))
        )
    );
    io.info(&top);
    for line in lines {
        let l = format!(
            "{}{}{}",
            b(io, "│ "),
            pyrt::ljust(
                pyrt::cprefix(line, width.saturating_sub(2)),
                width.saturating_sub(2)
            ),
            b(io, "│")
        );
        io.info(&l);
    }
    let bottom = b(io, &format!("└{}┘", "─".repeat(width)));
    io.info(&bottom);
}

static MDNS_CACHE: Mutex<Option<Vec<String>>> = Mutex::new(None);

pub fn mdns_hosts(timeout: f64) -> Vec<String> {
    if g().demo {
        return vec!["node-a.local".into(), "node-b.local".into()];
    }
    let mut cache = MDNS_CACHE.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(c) = cache.as_ref() {
        return c.clone();
    }
    let mut hosts: BTreeSet<String> = BTreeSet::new();
    let (cmd, kill, dns_sd) = if pyrt::which("dns-sd").is_some() {
        (sv(&["dns-sd", "-B", "_ssh._tcp", "local."]), true, true)
    } else if pyrt::which("avahi-browse").is_some() {
        (sv(&["avahi-browse", "-tp", "_ssh._tcp"]), false, false)
    } else {
        *cache = Some(Vec::new());
        return Vec::new();
    };
    let parse = |line: &str, hosts: &mut BTreeSet<String>| {
        if dns_sd {
            let parts = pyrt::split_ws(line);
            if parts.len() >= 7 && parts[1].starts_with("Add") {
                let mut name = parts[6..].join(" ");
                if name.ends_with(" SSH") {
                    name.truncate(name.len() - 4);
                }
                if !name.is_empty() && !name.contains(' ') {
                    hosts.insert(if name.ends_with(".local") {
                        name
                    } else {
                        format!("{name}.local")
                    });
                }
            }
        } else {
            let parts: Vec<&str> = line.split(';').collect();
            if parts.first() == Some(&"=") && parts.len() > 6 && !parts[6].is_empty() {
                let h = parts[6].trim_end_matches('.');
                hosts.insert(if h.contains('.') {
                    h.to_string()
                } else {
                    format!("{h}.local")
                });
            }
        }
    };
    let out = (|| -> Option<String> {
        use std::io::Read;
        let mut child = std::process::Command::new(&cmd[0])
            .args(&cmd[1..])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok()?;
        let mut so = child.stdout.take()?;
        let reader = std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = so.read_to_end(&mut b);
            b
        });
        if kill {
            std::thread::sleep(Duration::from_secs_f64(timeout));
            if let Some(pid) = rustix::process::Pid::from_raw(child.id() as i32) {
                let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
            }
        }
        let deadline = Instant::now() + Duration::from_secs_f64(timeout + 5.0);
        loop {
            if child.try_wait().ok()?.is_some() {
                break;
            }
            if Instant::now() >= deadline {
                // TimeoutExpired is swallowed; Python leaves the child running.
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // text=True decodes strictly: one bad byte raises, and the except
        // swallows every host.
        let b = reader.join().ok()?;
        let text = String::from_utf8(b).ok()?;
        Some(text.replace("\r\n", "\n").replace('\r', "\n"))
    })();
    if let Some(out) = out {
        for line in pyrt::splitlines(&out, false) {
            parse(line, &mut hosts);
        }
    }
    let v: Vec<String> = hosts.into_iter().collect();
    *cache = Some(v.clone());
    v
}

pub fn pick_host(io: &mut dyn Io, prompt: &str, default: &str) -> PyResult<String> {
    let hosts = mdns_hosts(2.5);
    let mut items = hosts.clone();
    let mut keep = None;
    if !default.is_empty() && !hosts.iter().any(|h| h == default) {
        let k = format!("keep current: {default}");
        items.push(k.clone());
        keep = Some(k);
    }
    items.push("enter manually".into());
    if hosts.is_empty() && keep.is_none() {
        return io.text(&format!("{prompt}: "), default);
    }
    let preselect = match &keep {
        Some(k) => items.iter().position(|i| i == k).unwrap_or(0),
        None => hosts.iter().position(|h| h == default).unwrap_or(0),
    };
    let sel = io.menu(&format!("{prompt} (mDNS):"), &items, false, preselect)?;
    if items[sel] == "enter manually" {
        return io.text(&format!("{prompt}: "), default);
    }
    if keep.as_deref() == Some(items[sel].as_str()) {
        return Ok(default.to_string());
    }
    Ok(items[sel].clone())
}

pub fn placeholders(example: &str) -> PyResult<Vec<String>> {
    let text = pyrt::read_text(example)?;
    let mut out: Vec<String> = Vec::new();
    let re = rx(r"<([^>]+)>");
    for line in text.split_inclusive('\n') {
        if pyrt::lstrip(line).starts_with('#') {
            continue;
        }
        for c in re.captures_iter(line) {
            if !out.iter().any(|o| o == &c[1]) {
                out.push(c[1].to_string());
            }
        }
    }
    Ok(out)
}

pub fn render_env(
    example: &str,
    values: &Values,
    steer_mode: Option<&str>,
    steering: bool,
    steer_key: Option<&str>,
) -> PyResult<String> {
    let mut text = pyrt::read_text(example)?;
    for (key, val) in values {
        text = text.replace(&format!("<{key}>"), val);
    }
    if let Some(m) = steer_mode.filter(|m| !m.is_empty()) {
        text = rx(r"(?m)^STEER_MODE=.*$")
            .replace_all(&text, NoExpand(&format!("STEER_MODE={m}")))
            .into_owned();
    }
    if !steering && let Some(k) = steer_key.filter(|k| !k.is_empty()) {
        text = rx(&format!(r"(?m)^{k}=.*$"))
            .replace_all(&text, NoExpand(&format!("{k}=")))
            .into_owned();
    }
    Ok(text)
}

/// Python `float(s)`
fn py_float(s: &str) -> PyResult<f64> {
    let t = pyrt::strip(s);
    let ok_underscores = !t.starts_with('_') && !t.ends_with('_') && !t.contains("__");
    let cleaned = if ok_underscores {
        t.replace('_', "")
    } else {
        t.to_string()
    };
    let lower = cleaned.to_lowercase();
    let body = lower.trim_start_matches(['+', '-']);
    let special = matches!(body, "inf" | "infinity" | "nan");
    if !special
        && !body
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | '+' | '-'))
    {
        return Err(PyExc::value_error(format!(
            "could not convert string to float: {}",
            pycompat::str_repr(s)
        )));
    }
    cleaned.parse::<f64>().map_err(|_| {
        PyExc::value_error(format!(
            "could not convert string to float: {}",
            pycompat::str_repr(s)
        ))
    })
}

/// Python `int(s)`
fn py_int(s: &str) -> PyResult<i64> {
    let t = pyrt::strip(s);
    let digits = t.trim_start_matches(['+', '-']);
    let valid = !digits.is_empty()
        && !digits.starts_with('_')
        && !digits.ends_with('_')
        && !digits.contains("__")
        && digits.chars().all(|c| c.is_ascii_digit() || c == '_')
        && t.len() - digits.len() <= 1;
    if !valid {
        return Err(PyExc::value_error(format!(
            "invalid literal for int() with base 10: {}",
            pycompat::str_repr(s)
        )));
    }
    t.replace('_', "")
        .parse::<i64>()
        .map_err(|_| PyExc::value_error("int too large"))
}

pub fn validate_lane_env(lane: &Lane, env_text: &str) -> PyResult<(Vec<String>, Vec<String>)> {
    let mut errors = Vec::new();
    let warnings = Vec::new();
    let env = env_pairs(env_text, r"(?m)^([A-Z_]+)=(\S*)");
    let nodes = lane.nodes();
    if nodes > 1 {
        for key in ["MASTER_ADDR", "VLLM_HOST_IP", "WORKER_VLLM_HOST_IP"] {
            let v = get(&env, key).unwrap_or("");
            if v.ends_with(".local") {
                errors.push(format!(
                    "{key}={v} — serving containers cannot resolve .local names (host networking, no avahi inside): silent rendezvous timeouts / post-NCCL hangs. Use the literal fabric IP."
                ));
            }
        }
    }
    if lane.start_script.unwrap_or("").starts_with("start-qwen38") {
        let ple = get(&env, "VLLM_PLE_CPU_OFFLOAD").unwrap_or("1");
        let util = match get(&env, "GPU_MEMORY_UTILIZATION").unwrap_or("0.90") {
            "" => 0.90,
            s => py_float(s)?,
        };
        let ctx = match get(&env, "MAX_MODEL_LEN").unwrap_or("262144") {
            "" => 262144,
            s => py_int(s)?,
        };
        if ple == "1" && nodes > 1 {
            errors.push(
                "VLLM_PLE_CPU_OFFLOAD=1 is rejected by the arm64 day-0 image at nnodes=2 (2026-09-01: crash-looped a 2x Spark boot). Set it to 0 and keep util <= 0.88."
                    .into(),
            );
        }
        if ple == "0" {
            let budget_ok = if ctx <= 131072 {
                util <= 0.88
            } else {
                util <= 0.80
            };
            if !budget_ok {
                errors.push(format!(
                    "PLE in HBM (~25.5 GB/rank) + util {} + ctx {ctx} exceeds the GB10 unified-memory envelope: util <= 0.88 at <=131K ctx, or util <= 0.80 at 262K. A miss wedges the node (0% free -> earlyoom cannot kill CUDA-stuck procs).",
                    pycompat::fmt::float_repr(util)
                ));
            }
        }
    }
    Ok((errors, warnings))
}

pub fn read_lane_env() -> PyResult<Values> {
    let mut vals = Values::new();
    let set = |vals: &mut Values, k: &str, v: &str| {
        if !vals.contains_key(k) {
            vals.insert(k.to_string(), v.to_string());
        }
    };
    for lane in lanes() {
        let path = join(&g().here, lane.target);
        if !pyrt::exists(&path) {
            continue;
        }
        let env = env_dict(&pyrt::read_text(&path).map_err(|e| {
            e.frame(setup_frame(
                589,
                "read_lane_env",
                "    env = dict(re.findall(r\"(?m)^([A-Z_]+)=(\\S+)\", f.read()))\n                                                   ~~~~~~^^\n",
            ))
        })?);
        if let Some(v) = truthy(&env, "MASTER_ADDR") {
            set(&mut vals, "head-ip", v);
            set(&mut vals, "host", v);
        }
        if let Some(v) = truthy(&env, "HEAD_LAN_IP") {
            set(&mut vals, "lan-ip", v);
        }
        if let Some(v) = truthy(&env, "WORKER_HOST") {
            set(&mut vals, "worker-ip", v);
        }
        if let Some(v) = truthy(&env, "WORKER_VLLM_HOST_IP") {
            set(&mut vals, "worker-fabric-ip", v);
        }
        for i in ["2", "3"] {
            if let Some(w) = truthy(&env, &format!("WORKER{i}_HOST")) {
                set(&mut vals, &format!("worker{i}-ip"), w);
            }
        }
        let src = truthy(&env, "HF_CACHE")
            .or_else(|| truthy(&env, "MODELS"))
            .unwrap_or("");
        if let Some(c) = rx(r"/home/([^/]+)/").captures(src) {
            set(&mut vals, "user", &c[1]);
        }
    }
    Ok(vals)
}

pub fn lane_env(lane_idx: usize, values: &Values) -> PyResult<Env> {
    let lane = &lanes()[lane_idx];
    let path = join(&g().here, lane.target);
    let text = if pyrt::exists(&path) {
        pyrt::read_text(&path)?
    } else {
        render_env(&join(&g().here, lane.example), values, None, true, None)?
    };
    let mut env = Env::new();
    for c in rx(r"(?m)^([A-Z0-9_]+)=(.*)$").captures_iter(&text) {
        let words = pycompat::shlex::split_with(&c[2], true).map_err(|m| {
            let raise = if m == "No closing quotation" {
                "  File \"/usr/lib/python3.14/shlex.py\", line 189, in read_token\n    raise ValueError(\"No closing quotation\")\n"
            } else {
                "  File \"/usr/lib/python3.14/shlex.py\", line 208, in read_token\n    raise ValueError(\"No escaped character\")\n"
            };
            PyExc::value_error(m).frame(raise).frame(SHLEX_SPLIT_FRAMES).frame(setup_frame(
                621,
                "lane_env",
                "    words = shlex.split(value, comments=True)\n",
            ))
        })?;
        env.insert(c[1].to_string(), words.join(" "));
    }
    Ok(env)
}

pub fn ssh_key_args() -> Vec<String> {
    let mut key = pyrt::env_or("WEIGHTLESS_SSH_KEY", "");
    if key.is_empty() {
        let default =
            pyrt::expanduser("~/Library/Application Support/NVIDIA/Sync/config/nvsync.key");
        if pyrt::exists(&default) {
            key = default;
        }
    }
    if key.is_empty() {
        Vec::new()
    } else {
        vec!["-i".into(), key]
    }
}

fn user_of(values: &Values) -> String {
    values
        .get("user")
        .cloned()
        .unwrap_or_else(|| pyrt::env_or("USER", ""))
}

pub fn node_command(
    values: &Values,
    ssh_host: Option<&str>,
    command: &str,
    worker: Option<&str>,
) -> Vec<String> {
    let user = user_of(values);
    let mut command = command.to_string();
    if let Some(w) = worker.filter(|w| !w.is_empty()) {
        let mut inner = sv(&["ssh", "-o", "BatchMode=yes"]);
        inner.extend(ssh_key_args());
        inner.push(format!("{user}@{w}"));
        inner.push(command);
        command = pycompat::shlex::join(&inner);
    }
    let host = match ssh_host.filter(|h| !h.is_empty()) {
        Some(h) => h.to_string(),
        None => values
            .get("head-ip")
            .cloned()
            .unwrap_or_else(|| "<head-ip>".into()),
    };
    let mut argv = sv(&["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=8"]);
    argv.extend(ssh_key_args());
    argv.push(format!("{user}@{host}"));
    argv.push(command);
    argv
}

pub fn lane_workers(lane_idx: usize, env: &Env) -> Vec<String> {
    (1..lanes()[lane_idx].nodes())
        .map(|n| {
            let s = if n > 1 { n.to_string() } else { String::new() };
            env.get(&format!("WORKER{s}_HOST"))
                .cloned()
                .unwrap_or_else(|| format!("<worker{s}-ip>"))
        })
        .collect()
}

/// `hf_token()`: only `OSError` is swallowed; a token file that is not UTF-8
/// raises `UnicodeDecodeError` through it.
pub fn hf_token() -> PyResult<String> {
    let mut token = pyrt::strip(&pyrt::env_or("HF_TOKEN", "")).to_string();
    if token.is_empty() {
        match pyrt::read_text(&pyrt::expanduser("~/.cache/huggingface/token")) {
            Ok(t) => token = pyrt::strip(&t).to_string(),
            Err(e) if e.is_oserror() => {}
            Err(e) => {
                return Err(e.frame(format!(
                    "  File \"{}\", line 659, in hf_token\n    token = f.read().strip()\n            ~~~~~~^^\n",
                    join(&g().here, "setup.py")
                )));
            }
        }
    }
    Ok(token)
}

pub type Step = (String, Vec<String>);

pub fn asset_commands(
    lane_idx: usize,
    values: &Values,
    ssh_host: Option<&str>,
) -> PyResult<Vec<Step>> {
    if g().demo {
        return Ok(Vec::new());
    }
    let lane = &lanes()[lane_idx];
    let env = lane_env(lane_idx, values)?;
    let user = user_of(values);
    let cache = env
        .get("HF_CACHE")
        .cloned()
        .unwrap_or_else(|| format!("/home/{user}/.cache/huggingface"));
    let workers = lane_workers(lane_idx, &env);
    let worker_cache = env
        .get("WORKER_HF_CACHE")
        .cloned()
        .unwrap_or_else(|| cache.clone());
    let repo = match truthy(&env, "MODEL")
        .or_else(|| truthy(&env, "WEIGHTLESS_MODEL"))
        .or_else(|| truthy(&env, "MODEL_ID"))
    {
        Some(r) => r.to_string(),
        None => req(lane.model_repo, "model_repo")?.to_string(),
    };
    let local_model = repo.starts_with('/');
    let local_host = match repo.strip_prefix("/cache/huggingface/") {
        Some(_) => format!("{cache}{}", &repo["/cache/huggingface".len()..]),
        None => repo.clone(),
    };
    let model_dir = format!("models--{}", repo.replace('/', "--"));
    let image = match env.get(req(lane.image_key, "image_key")?) {
        Some(i) => i.clone(),
        None => req(lane.docker_image, "docker_image")?.to_string(),
    };
    let q = pycompat::shlex::quote;
    let mut steps: Vec<Step> = Vec::new();
    let mut add = |desc: String, command: String, worker: Option<&str>| {
        steps.push((desc, node_command(values, ssh_host, &command, worker)));
    };
    let dl_pre = "IFS= read -r HF_TOKEN; export HF_TOKEN; if [ ! -x \"$HOME/.cache/weightless-hf/bin/hf\" ]; then python3 -m venv \"$HOME/.cache/weightless-hf\" && \"$HOME/.cache/weightless-hf/bin/pip\" install huggingface_hub || exit 1; fi; ";
    let dl = |dl_args: &[String]| -> String {
        let quoted = pycompat::shlex::join(dl_args);
        format!(
            "{dl_pre}HF_HUB_OFFLINE=1 \"$HOME/.cache/weightless-hf/bin/hf\" download {quoted} || {{ echo \"cache incomplete — fetching online\"; unset HF_HUB_OFFLINE TRANSFORMERS_OFFLINE; \"$HOME/.cache/weightless-hf/bin/hf\" download {quoted}; }}"
        )
    };
    if !local_model {
        let revision = if matches!(lane_idx, 0 | 10) {
            truthy(&env, "DSPARK_REVISION")
        } else if matches!(lane_idx, 6 | 7) {
            truthy(&env, "MODEL_REVISION")
        } else {
            None
        };
        let mut args = vec![repo.clone(), "--cache-dir".into(), cache.clone()];
        if let Some(r) = revision {
            args.push("--revision".into());
            args.push(r.to_string());
        }
        add(format!("download model weights: {repo}"), dl(&args), None);
    }
    if lane_idx == 7
        && get(&env, "SPECULATIVE_MODE").unwrap_or("dflash") == "dflash"
        && let Some(drafter) = truthy(&env, "DRAFTER_MODEL_ID")
    {
        let mut dargs = vec![drafter.to_string(), "--cache-dir".into(), cache.clone()];
        if let Some(r) = truthy(&env, "DRAFTER_REVISION") {
            dargs.push("--revision".into());
            dargs.push(r.to_string());
        }
        add(
            format!("download DFlash drafter: {drafter}"),
            dl(&dargs),
            None,
        );
    }
    for worker in &workers {
        let dest = format!("{user}@{worker}:{worker_cache}/");
        let mkdir = pycompat::shlex::join(&[
            "ssh".to_string(),
            "-o".into(),
            "BatchMode=yes".into(),
            format!("{user}@{worker}"),
            format!("mkdir -p {}", q(&worker_cache)),
        ]);
        let rsync = |src: String| {
            pycompat::shlex::join(&[
                "rsync".to_string(),
                "-a".into(),
                "--partial".into(),
                "--progress".into(),
                "-s".into(),
                "-e".into(),
                "ssh -o BatchMode=yes".into(),
                src,
                dest.clone(),
            ])
        };
        if local_model {
            add(
                format!("rsync local model dir to worker {worker} (fabric)"),
                format!("{mkdir} && {}", rsync(local_host.clone())),
                None,
            );
        } else {
            add(
                format!("rsync model cache to worker {worker} (fabric)"),
                format!("{mkdir} && {}", rsync(format!("{cache}/{model_dir}"))),
                None,
            );
        }
    }
    let mut nodes: Vec<Option<&str>> = vec![None];
    nodes.extend(workers.iter().map(|w| Some(w.as_str())));
    for worker in nodes {
        let worker = worker.filter(|w| !w.is_empty());
        let node_cache = if worker.is_some() {
            worker_cache.clone()
        } else {
            cache.clone()
        };
        let label = worker.unwrap_or("head");
        if matches!(lane_idx, 0 | 2 | 3 | 4 | 10) && !local_model {
            let link = format!("{node_cache}/hub/{model_dir}");
            let source = format!("{node_cache}/{model_dir}");
            add(
                format!("expose HF hub cache on {label}"),
                format!(
                    "mkdir -p {} && if [ ! -e {} ] && [ ! -L {} ]; then ln -s {} {}; elif [ ! {} -ef {} ]; then rsync -a --progress --link-dest={} {} {}; fi",
                    q(&format!("{node_cache}/hub")),
                    q(&link),
                    q(&link),
                    q(&format!("../{model_dir}")),
                    q(&link),
                    q(&link),
                    q(&source),
                    q(&source),
                    q(&format!("{source}/")),
                    q(&format!("{link}/"))
                ),
                worker,
            );
        }
        if lane.local_image.unwrap_or(false) && Some(image.as_str()) == lane.docker_image {
            add(
                format!(
                    "verify recipe's locally built image on {label} (see lanes/glm53xl/README.md)"
                ),
                format!("docker image inspect {}", q(&image)),
                worker,
            );
        } else {
            add(
                format!("pull Docker image on {label}: {image}"),
                format!("docker pull {}", q(&image)),
                worker,
            );
        }
        if lane_idx == 1 {
            let models = env
                .get("MODELS")
                .ok_or_else(|| PyExc::key_error("MODELS"))?;
            let weights = format!("{models}/Qwen3.8-27B-NVFP4");
            let root = format!("{node_cache}/{model_dir}");
            add(
                format!("stage mounted model directory on {label}: {weights}"),
                format!(
                    "revision=$(cat {}) && mkdir -p {} && rsync -aL --partial --progress {}\"$revision\"/ {}",
                    q(&format!("{root}/refs/main")),
                    q(&weights),
                    q(&format!("{root}/snapshots/")),
                    q(&format!("{weights}/"))
                ),
                worker,
            );
        }
        let steer = get(&env, lane.steer_key).unwrap_or("");
        if !steer.is_empty() {
            let fname = pyrt::basename(steer);
            let vector_repo = lane.vector_repo.ok_or_else(|| {
                PyExc::key_error("vector_repo").frame(format!(
                    "  File \"{}\", line 770, in asset_commands\n    add(f\"download GLP vector on {{label}}: {{lane['vector_repo']}}\",\n                                           ~~~~^^^^^^^^^^^^^^^\n",
                    join(&g().here, "setup.py")
                ))
            })?;
            add(
                format!("download GLP vector on {label}: {vector_repo}"),
                dl(&[
                    vector_repo.to_string(),
                    fname.clone(),
                    "--local-dir".into(),
                    node_cache.clone(),
                ]),
                worker,
            );
            if lane_idx == 1 {
                let models = env
                    .get("MODELS")
                    .ok_or_else(|| PyExc::key_error("MODELS"))?;
                let dest = format!("{models}/cvec");
                add(
                    "stage Qwen vector in the /models mount".into(),
                    format!(
                        "mkdir -p {} && cp {} {}",
                        q(&dest),
                        q(&format!("{node_cache}/{fname}")),
                        q(&format!("{dest}/{fname}"))
                    ),
                    worker,
                );
            }
        }
    }
    if lane_idx == 1 && get(&env, "STEER_MODE") == Some("lora") {
        let adapter = "Qwen3.8-27B-refusal-abliterated-lora-r1-down_proj-L1-63-a1.safetensors";
        let mount = env
            .get("QWEN_LORA_DIR")
            .cloned()
            .unwrap_or_else(|| "/models/lora/qwen-abliterated".into());
        if !mount.starts_with("/models/") {
            return Err(PyExc::value_error(
                "QWEN_LORA_DIR must be inside the recipe's /models mount",
            ));
        }
        let models = env
            .get("MODELS")
            .ok_or_else(|| PyExc::key_error("MODELS"))?;
        let dest = format!("{models}{}", &mount["/models".len()..]);
        let config = r#"{"peft_type": "LORA", "r": 1, "lora_alpha": 1, "bias": "none", "task_type": "CAUSAL_LM", "target_modules": ["mlp.down_proj"]}"#;
        let vector_repo = req(lane.vector_repo, "vector_repo")?;
        add(
            "download Qwen LoRA adapter".into(),
            dl(&[
                vector_repo.to_string(),
                adapter.into(),
                "--local-dir".into(),
                cache.clone(),
            ]),
            None,
        );
        add(
            "package Qwen LoRA for the launcher".into(),
            format!(
                "mkdir -p {} && cp {} {} && printf '%s\\n' {} > {}",
                q(&dest),
                q(&format!("{cache}/{adapter}")),
                q(&format!("{dest}/adapter_model.safetensors")),
                q(config),
                q(&format!("{dest}/adapter_config.json"))
            ),
            None,
        );
    }
    Ok(steps)
}

pub fn prepare_assets(
    io: &mut dyn Io,
    lane_idx: usize,
    values: &Values,
    ssh_host: Option<&str>,
) -> PyResult<bool> {
    io.header("prepare assets");
    if g().demo {
        io.info("demo: asset preparation skipped");
        return Ok(true);
    }
    let token = hf_token().map_err(|e| {
        e.frame(format!(
            "  File \"{}\", line 797, in prepare_assets\n    token = hf_token()\n",
            join(&g().here, "setup.py")
        ))
    })?;
    let env = lane_env(lane_idx, values)?;
    if (truthy(&env, lanes()[lane_idx].steer_key).is_some()
        || get(&env, "STEER_MODE") == Some("lora"))
        && token.is_empty()
    {
        io.err("GLP repositories are gated: accept access on Hugging Face, then set HF_TOKEN or run hf auth login (~/.cache/huggingface/token) and retry.");
        return Ok(false);
    }
    let cmds = match asset_commands(lane_idx, values, ssh_host) {
        Ok(c) => c,
        Err(e) if e.kind() == "ValueError" => {
            io.err(&e.text());
            return Ok(false);
        }
        Err(e) => return Err(e),
    };
    for (desc, argv) in &cmds {
        io.info(&format!("$ {}", pycompat::shlex::join(argv)));
        if !io.confirm(&format!("run: {desc}?"), true)? {
            io.warn("asset preparation skipped — deploy aborted");
            return Ok(false);
        }
        io.info(desc);
        let input = if desc.starts_with("download ") {
            Some(format!("{token}\n"))
        } else {
            None
        };
        let rc = pyrt::run_input(argv, input.as_deref())?;
        if rc != 0 {
            io.err(&format!("FAILED ({rc}) — fix and re-run; aborting deploy"));
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn harden_steps(host: &str, workers: &[String]) -> Vec<Step> {
    let script = concat!(
        "set -e; CHG=0\n",
        "mkdir -p /etc/systemd/system.conf.d\n",
        "[ -f /etc/systemd/system.conf.d/watchdog.conf ] || ",
        "{ printf '[Manager]\\nRuntimeWatchdogSec=60\\n' ",
        "> /etc/systemd/system.conf.d/watchdog.conf; CHG=1; }\n",
        "[ -f /etc/sysctl.d/99-wedge-heal.conf ] || ",
        "{ printf 'kernel.softlockup_panic=1\\nkernel.hung_task_panic=1\\n",
        "kernel.panic=30\\n' > /etc/sysctl.d/99-wedge-heal.conf; CHG=1; }\n",
        "sysctl --system >/dev/null 2>&1 || true\n",
        "if ! grep -q '^USE_KDUMP=1' /etc/default/kdump-tools 2>/dev/null; then\n",
        "  if command -v nvidia-kdump-config >/dev/null; then\n",
        "    nvidia-kdump-config enable-vmcore-dump; CHG=1\n",
        "  else echo 'nvidia-kdump-config missing; kdump NOT armed' >&2; fi\n",
        "fi\n",
        "if grep -q 'crashkernel=1G-:0M' /proc/cmdline || ",
        "! grep -q crashkernel /proc/cmdline; then\n",
        "  echo crashdump-armed-REBOOT-REQUIRED\n",
        "else echo crashdump-armed-active; fi\n",
        "cat > /usr/local/sbin/spark-thermal-caps.sh <<'CAPS'\n",
        "#!/bin/bash\n",
        "# GB10 hard-lock mitigation (thermal class).\n",
        "# GPU: lock SM clocks 300-2100 MHz (under the ~2197 throttle floor).\n",
        "# CPU: cap every policy at 2.4 GHz (zero measured perf cost).\n",
        "GPUOK=0\n",
        "for i in 1 2 3 4 5; do\n",
        "  nvidia-smi -pm 1 >/dev/null 2>&1 && ",
        "nvidia-smi -lgc 300,2100 >/dev/null 2>&1 && { GPUOK=1; break; }\n",
        "  sleep 5\n",
        "done\n",
        "[ $GPUOK = 1 ] || echo 'gpu clock cap FAILED to apply' >&2\n",
        "for p in /sys/devices/system/cpu/cpufreq/policy*/scaling_max_freq; do\n",
        "  echo 2400000 > \"$p\" 2>/dev/null || true\n",
        "done\n",
        "CAPS\n",
        "chmod 755 /usr/local/sbin/spark-thermal-caps.sh\n",
        "cat > /etc/systemd/system/spark-thermal-caps.service <<'UNIT'\n",
        "[Unit]\n",
        "Description=Spark thermal caps (GPU 2100MHz, CPU 2.4GHz max)\n",
        "After=multi-user.target\n",
        "\n",
        "[Service]\n",
        "Type=oneshot\n",
        "ExecStart=/usr/local/sbin/spark-thermal-caps.sh\n",
        "RemainAfterExit=yes\n",
        "\n",
        "[Install]\n",
        "WantedBy=multi-user.target\n",
        "UNIT\n",
        "systemctl daemon-reload\n",
        "systemctl enable --now spark-thermal-caps.service >/dev/null 2>&1 || true\n",
        "[ $CHG = 1 ] && systemctl daemon-reexec || true\n",
        "echo node-hardening-ok\n",
    );
    let b64 = base64::engine::general_purpose::STANDARD.encode(script.as_bytes());
    let mut steps = vec![(
        "harden head: watchdog + panic sysctls + kdump + thermal caps (sudo may prompt)"
            .to_string(),
        vec![
            "ssh".into(),
            "-t".into(),
            host.to_string(),
            format!("echo {b64} | base64 -d | sudo bash"),
        ],
    )];
    for w in workers {
        steps.push((
            format!("harden {w}: watchdog + panic sysctls + kdump + thermal caps (sudo may prompt)"),
            vec![
                "ssh".into(),
                "-t".into(),
                host.to_string(),
                format!("echo {b64} | base64 -d > /tmp/.weightless-harden.sh && ssh -t {w} 'sudo bash /tmp/.weightless-harden.sh'"),
            ],
        ));
    }
    steps
}

fn worker_values(values: &Values) -> Vec<String> {
    ["worker-ip", "worker2-ip", "worker3-ip"]
        .iter()
        .filter_map(|k| values.get(*k).filter(|w| !w.is_empty()).cloned())
        .collect()
}

pub fn deploy_commands(
    lane_idx: usize,
    values: &Values,
    ssh_host: Option<&str>,
) -> PyResult<Vec<Step>> {
    if g().demo {
        return Ok(Vec::new());
    }
    let here = &g().here;
    let user = user_of(values);
    let lane = &lanes()[lane_idx];
    let host_or = |fallback: &str| match ssh_host.filter(|h| !h.is_empty()) {
        Some(h) => h.to_string(),
        None => values
            .get("head-ip")
            .cloned()
            .unwrap_or_else(|| fallback.to_string()),
    };
    if lane.nodes() > 1 {
        let head = format!("{user}@{}", host_or("<head-ip>"));
        let remote = req(lane.remote_dir, "remote_dir")?;
        let r = join(here, &pyrt::dirname(lane.example));
        let recipe_files = req(lane.recipe_files, "recipe_files")?;
        let mut sync_steps: Vec<Step> = vec![(
            format!("prepare {head}:{remote}/"),
            vec![
                "ssh".into(),
                head.clone(),
                format!("mkdir -p {remote}/patches {remote}/files"),
            ],
        )];
        let subs: BTreeSet<String> = recipe_files.iter().map(|f| pyrt::dirname(f)).collect();
        for sub in subs {
            let group: Vec<&str> = recipe_files
                .iter()
                .copied()
                .filter(|f| pyrt::dirname(f) == sub)
                .collect();
            let dest = format!(
                "{head}:{remote}/{}",
                if sub.is_empty() {
                    String::new()
                } else {
                    format!("{sub}/")
                }
            );
            let mut argv = vec!["scp".to_string()];
            argv.extend(group.iter().map(|f| join(&r, f)));
            argv.push(dest);
            let label = if sub.is_empty() {
                String::new()
            } else {
                format!(" ({sub}/)")
            };
            sync_steps.push((format!("sync env + recipe files{label}"), argv));
        }
        let mut patches = vec![req(lane.hotfix, "hotfix")?];
        patches.extend(lane.extra_patches.unwrap_or(&[]).iter().copied());
        let mut argv = vec!["scp".to_string()];
        argv.extend(patches.iter().map(|p| join(&join(here, "patches"), p)));
        argv.push(format!("{head}:{remote}/patches/"));
        sync_steps.push(("sync steering hotfix + extra patches".into(), argv));
        let drop: String = worker_values(values)
            .iter()
            .map(|w| format!("; ssh {w} 'echo 3 | sudo -n tee /proc/sys/vm/drop_caches >/dev/null 2>&1' || true"))
            .collect();
        sync_steps.push((
            "drop page caches on all nodes (skippable)".into(),
            vec![
                "ssh".into(),
                head.clone(),
                format!(
                    "echo 3 | sudo -n tee /proc/sys/vm/drop_caches >/dev/null 2>&1 || true{drop}"
                ),
            ],
        ));
        sync_steps.push((
            "boot the stack (start script syncs the worker itself)".into(),
            vec![
                "ssh".into(),
                head.clone(),
                format!(
                    "cd {remote} && bash {}",
                    req(lane.start_script, "start_script")?
                ),
            ],
        ));
        let workers = worker_values(values);
        let at = sync_steps.len() - 1;
        sync_steps.splice(at..at, harden_steps(&head, &workers));
        if lane_idx == 4 {
            let worker = values
                .get("worker-ip")
                .cloned()
                .unwrap_or_else(|| "<worker-ip>".into());
            let staged: Vec<String> = recipe_files
                .iter()
                .filter(|f| f.starts_with("files/"))
                .map(|f| format!("{remote}/{f}"))
                .collect();
            let at = sync_steps.len() - 1;
            sync_steps.insert(
                at,
                (
                    "sync Inkling patches to worker".into(),
                    vec![
                        "ssh".into(),
                        head.clone(),
                        format!("ssh {user}@{worker} mkdir -p {remote}/files && scp {} {user}@{worker}:{remote}/files/", staged.join(" ")),
                    ],
                ),
            );
        }
        return Ok(sync_steps);
    }
    if lane.nodes() == 1 && lane.remote_dir.is_some_and(|r| !r.is_empty()) {
        let host = format!("{user}@{}", host_or("<node-host>"));
        let remote = req(lane.remote_dir, "remote_dir")?;
        let recipe = pyrt::dirname(lane.example);
        let hotfix = lane.hotfix.filter(|h| !h.is_empty());
        let start_script = req(lane.start_script, "start_script")?;
        let mut steps: Vec<Step> = vec![
            (
                format!(
                    "prepare {host}:{remote}/ (repo-shaped: recipe{})",
                    if hotfix.is_some() { " + patches" } else { "" }
                ),
                vec![
                    "ssh".into(),
                    host.clone(),
                    format!(
                        "mkdir -p {remote}/{recipe}{}",
                        if hotfix.is_some() {
                            format!(" {remote}/patches")
                        } else {
                            String::new()
                        }
                    ),
                ],
            ),
            (
                "sync serve script + env".into(),
                vec![
                    "scp".into(),
                    join(&join(here, &recipe), start_script),
                    join(here, lane.target),
                    format!("{host}:{remote}/{recipe}/"),
                ],
            ),
        ];
        if let Some(h) = hotfix {
            steps.push((
                "sync steering hotfix".into(),
                vec![
                    "scp".into(),
                    join(&join(here, "patches"), h),
                    format!("{host}:{remote}/patches/"),
                ],
            ));
        }
        steps.push((
            "boot the container".into(),
            vec![
                "ssh".into(),
                host.clone(),
                format!("bash {remote}/{recipe}/{start_script}"),
            ],
        ));
        let at = steps.len() - 1;
        steps.splice(at..at, harden_steps(&host, &[]));
        return Ok(steps);
    }
    let host = format!(
        "{user}@{}",
        ssh_host.filter(|h| !h.is_empty()).unwrap_or("<node-host>")
    );
    let remote = "dspark-deploy";
    Ok(vec![
        (
            format!("prepare {host}:{remote}/"),
            vec![
                "ssh".into(),
                host.clone(),
                format!("mkdir -p {remote}/lanes/qwen {remote}/patches"),
            ],
        ),
        (
            "sync serve script + env".into(),
            vec![
                "scp".into(),
                join(&join(&join(here, "lanes"), "qwen"), "serve-qwen38.sh"),
                join(&join(&join(here, "lanes"), "qwen"), ".env.qwen"),
                format!("{host}:{remote}/lanes/qwen/"),
            ],
        ),
        (
            "sync steering hotfix".into(),
            vec![
                "scp".into(),
                join(
                    &join(here, "patches"),
                    "hotfix-qwen38-steering-projective.py",
                ),
                format!("{host}:{remote}/patches/"),
            ],
        ),
        (
            "boot the container".into(),
            vec![
                "ssh".into(),
                host.clone(),
                format!("bash {remote}/lanes/qwen/serve-qwen38.sh"),
            ],
        ),
    ])
}

pub fn vector_paths(lane_idx: usize) -> PyResult<Option<(String, String)>> {
    let lane = &lanes()[lane_idx];
    let env_path = join(&g().here, lane.target);
    if !pyrt::exists(&env_path) {
        return Ok(None);
    }
    let env = env_dict(&pyrt::read_text(&env_path)?);
    let steer = get(&env, lane.steer_key).unwrap_or("");
    if steer.is_empty() {
        return Ok(None);
    }
    let fname = pyrt::basename(steer);
    let local = join(&join(&g().here, ".vectors"), &fname);
    if lane.nodes() > 1 {
        let hf = get(&env, "HF_CACHE").unwrap_or("~/.cache/huggingface");
        let home_rel = if hf.starts_with("/home/") {
            match hf.splitn(4, '/').nth(3) {
                Some(r) => r.to_string(),
                None => return Err(PyExc::new("IndexError", "list index out of range")),
            }
        } else {
            ".cache/huggingface".to_string()
        };
        return Ok(Some((local, format!("{home_rel}/{fname}"))));
    }
    let models = get(&env, "MODELS").unwrap_or("");
    if models.is_empty() {
        return Ok(None);
    }
    let base = pyrt::basename(models.trim_end_matches('/'));
    Ok(Some((local, format!("{base}/cvec/{fname}"))))
}

/// DEPLOY_MAP: remote files each lane deploys, paired with their local sources.
pub fn deploy_map(lane_idx: usize) -> PyResult<&'static [(&'static str, &'static str)]> {
    Ok(match lane_idx {
        0 => &[
            ("lanes/anemll/.env.dsv4", "dspark-miaai/.env.dsv4"),
            (
                "lanes/anemll/docker-compose.dsv4.yml",
                "dspark-miaai/docker-compose.dsv4.yml",
            ),
            (
                "lanes/anemll/start-deepseek-v4-flash-dspark.sh",
                "dspark-miaai/start-deepseek-v4-flash-dspark.sh",
            ),
            (
                "patches/hotfix-dsv4-steering-projective.py",
                "dspark-miaai/patches/hotfix-dsv4-steering-projective.py",
            ),
        ],
        1 => &[
            (
                "lanes/qwen/serve-qwen38.sh",
                "dspark-deploy/lanes/qwen/serve-qwen38.sh",
            ),
            ("lanes/qwen/.env.qwen", "dspark-deploy/lanes/qwen/.env.qwen"),
            (
                "patches/hotfix-qwen38-steering-projective.py",
                "dspark-deploy/patches/hotfix-qwen38-steering-projective.py",
            ),
        ],
        2 => &[
            (
                "lanes/qwen38fn/.env.qwen38fn",
                "dspark-qwen38fn/.env.qwen38fn",
            ),
            (
                "lanes/qwen38fn/start-qwen38-flash-next-dspark.sh",
                "dspark-qwen38fn/start-qwen38-flash-next-dspark.sh",
            ),
            (
                "patches/hotfix-qwen38fn-steering-projective.py",
                "dspark-qwen38fn/patches/hotfix-qwen38fn-steering-projective.py",
            ),
            (
                "patches/patch-qwen38fn-ple-fp8-nvfp4.py",
                "dspark-qwen38fn/patches/patch-qwen38fn-ple-fp8-nvfp4.py",
            ),
        ],
        3 => &[
            ("lanes/glm53/.env.glm53", "dspark-glm53/.env.glm53"),
            (
                "lanes/glm53/start-glm53-flash-dspark.sh",
                "dspark-glm53/start-glm53-flash-dspark.sh",
            ),
            (
                "patches/hotfix-glm53-steering-projective.py",
                "dspark-glm53/patches/hotfix-glm53-steering-projective.py",
            ),
            (
                "patches/vendor/sparse_attn_indexer_kpool_sm121.py",
                "dspark-glm53/patches/sparse_attn_indexer_kpool_sm121.py",
            ),
        ],
        4 => &[
            ("lanes/inkling/.env.inkling", "dspark-inkling/.env.inkling"),
            (
                "lanes/inkling/start-inkling-sm121.sh",
                "dspark-inkling/start-inkling-sm121.sh",
            ),
            (
                "patches/hotfix-inkling-steering-projective.py",
                "dspark-inkling/hotfix-inkling-steering-projective.py",
            ),
            (
                "patches/hotfix-inkling-gb10-load-reclaim.py",
                "dspark-inkling/hotfix-inkling-gb10-load-reclaim.py",
            ),
            (
                "patches/hotfix-inkling-sm121-relattn.py",
                "dspark-inkling/hotfix-inkling-sm121-relattn.py",
            ),
            (
                "lanes/inkling/files/fa4_rel_attention-sm121.py",
                "dspark-inkling/files/fa4_rel_attention-sm121.py",
            ),
            (
                "lanes/inkling/files/inkling-model-gb10.py",
                "dspark-inkling/files/inkling-model-gb10.py",
            ),
            (
                "lanes/inkling/files/inkling-model-gb10-steered.py",
                "dspark-inkling/files/inkling-model-gb10-steered.py",
            ),
        ],
        5 => &[
            (
                "lanes/glm53tp2/.env.glm53tp2",
                "dspark-glm53tp2/.env.glm53tp2",
            ),
            (
                "lanes/glm53tp2/start-glm53-flash-tp2.sh",
                "dspark-glm53tp2/start-glm53-flash-tp2.sh",
            ),
            (
                "patches/hotfix-glm53-steering-projective.py",
                "dspark-glm53tp2/patches/hotfix-glm53-steering-projective.py",
            ),
            (
                "patches/vendor/sparse_attn_indexer_kpool_sm121.py",
                "dspark-glm53tp2/patches/sparse_attn_indexer_kpool_sm121.py",
            ),
        ],
        6 => &[
            (
                "lanes/nemotron35/.env.nemotron35",
                "nemotron35-glp/lanes/nemotron35/.env.nemotron35",
            ),
            (
                "lanes/nemotron35/serve-nemotron35.sh",
                "nemotron35-glp/lanes/nemotron35/serve-nemotron35.sh",
            ),
            (
                "patches/hotfix-nemotron35-steering-projective.py",
                "nemotron35-glp/patches/hotfix-nemotron35-steering-projective.py",
            ),
        ],
        7 => &[
            (
                "lanes/museglimmer/.env.museglimmer",
                "museglimmer/lanes/museglimmer/.env.museglimmer",
            ),
            (
                "lanes/museglimmer/serve-museglimmer.sh",
                "museglimmer/lanes/museglimmer/serve-museglimmer.sh",
            ),
        ],
        9 => &[
            ("lanes/anemll/.env.dsv4vx", "dspark-visionexp/.env.dsv4vx"),
            (
                "lanes/anemll/docker-compose.dsv4.yml",
                "dspark-visionexp/docker-compose.dsv4.yml",
            ),
            (
                "lanes/anemll/start-deepseek-v4-flash-visionexp-dspark.sh",
                "dspark-visionexp/start-deepseek-v4-flash-visionexp-dspark.sh",
            ),
            (
                "patches/hotfix-dsv4-steering-projective.py",
                "dspark-visionexp/patches/hotfix-dsv4-steering-projective.py",
            ),
        ],
        10 => &[
            ("lanes/dsv4vl/.env.dsv4vl", "dspark-dsv4vl/.env.dsv4vl"),
            (
                "lanes/dsv4vl/docker-compose.dsv4vl.yml",
                "dspark-dsv4vl/docker-compose.dsv4vl.yml",
            ),
            (
                "lanes/dsv4vl/start-dsv4-vl-dspark.sh",
                "dspark-dsv4vl/start-dsv4-vl-dspark.sh",
            ),
            (
                "patches/hotfix-dsv4vl-steering-projective.py",
                "dspark-dsv4vl/patches/hotfix-dsv4vl-steering-projective.py",
            ),
        ],
        other => return Err(PyExc::new("KeyError", other.to_string())),
    })
}

/// CONTAINER_GREP, in dict order.
pub const CONTAINER_GREP: [(usize, &str); 10] = [
    (0, "deepseek"),
    (1, "qwen38"),
    (2, "qwen38fn"),
    (3, "glm53"),
    (4, "inkling-sm121"),
    (5, "glm53tp2"),
    (6, "nemotron35"),
    (7, "museglimmer"),
    (9, "visionexp"),
    (10, "vision-vl"),
];

fn container_grep(idx: usize) -> &'static str {
    CONTAINER_GREP
        .iter()
        .find(|(i, _)| *i == idx)
        .map(|(_, s)| *s)
        .unwrap_or("")
}

pub fn current_lanes(output: &str) -> Vec<(usize, String)> {
    let mut order: Vec<(usize, &str)> = CONTAINER_GREP.to_vec();
    order.sort_by_key(|a| std::cmp::Reverse(a.1.len()));
    let valid = rx(r"^[a-zA-Z0-9][a-zA-Z0-9_.-]*$");
    let mut running = Vec::new();
    for name in pyrt::splitlines(output, false) {
        let name = pyrt::strip(name);
        if !valid.is_match(name) {
            continue;
        }
        let lower = name.to_lowercase();
        for (idx, pat) in &order {
            if lower.contains(pat) {
                running.push((*idx, name.to_string()));
                break;
            }
        }
    }
    running
}

pub fn detect_current_lanes(
    values: &Values,
    ssh_host: Option<&str>,
    worker: Option<&str>,
) -> PyResult<Vec<(usize, String)>> {
    if g().demo {
        return Ok(Vec::new());
    }
    let argv = node_command(values, ssh_host, "docker ps --format '{{.Names}}'", worker);
    let r = pyrt::run(&argv).map_err(|e| {
        e.frame(setup_frame(
            2074,
            "_node_container_names",
            "    r = subprocess.run(argv, capture_output=True, text=True)\n",
        ))
    })?;
    if r.returncode != 0 {
        let at = worker
            .filter(|w| !w.is_empty())
            .or(ssh_host)
            .unwrap_or("None");
        return Err(PyExc::new(
            "RuntimeError",
            format!("cannot detect current lane on {at} (exit {})", r.returncode),
        ));
    }
    Ok(current_lanes(&r.stdout))
}

pub fn park_commands(
    lane_idx: usize,
    running: &[(usize, String)],
    values: &Values,
    ssh_host: Option<&str>,
    worker: Option<&str>,
) -> Vec<Step> {
    if g().demo {
        return Vec::new();
    }
    let at = worker
        .filter(|w| !w.is_empty())
        .or(ssh_host)
        .unwrap_or("None");
    running
        .iter()
        .filter(|(idx, _)| *idx != lane_idx)
        .map(|(_, name)| {
            (
                format!("park {name} on {at}"),
                node_command(
                    values,
                    ssh_host,
                    &pycompat::shlex::join(&["docker", "rm", "-f", name.as_str()]),
                    worker,
                ),
            )
        })
        .collect()
}

/// Old lanes and park commands, or Err(()) when an address is missing.
type Collected = Result<(BTreeSet<usize>, Vec<Step>), ()>;

pub fn park_other_lanes(
    io: &mut dyn Io,
    lane_idx: usize,
    values: &Values,
    ssh_host: Option<&str>,
) -> PyResult<bool> {
    if g().demo {
        return Ok(true);
    }
    let collected = (|| -> PyResult<Collected> {
        let running = detect_current_lanes(values, ssh_host, None)?;
        let mut old_lanes: BTreeSet<usize> = running
            .iter()
            .filter(|(i, _)| *i != lane_idx)
            .map(|(i, _)| *i)
            .collect();
        let mut cmds = park_commands(lane_idx, &running, values, ssh_host, None);
        let mut workers: BTreeSet<String> = lane_workers(lane_idx, &lane_env(lane_idx, values)?)
            .into_iter()
            .collect();
        let mut checked_lanes: BTreeSet<usize> = BTreeSet::new();
        let mut checked_workers: BTreeSet<String> = BTreeSet::new();
        loop {
            let todo: Vec<usize> = old_lanes.difference(&checked_lanes).copied().collect();
            for idx in todo {
                let env = lane_env(idx, values)?;
                for (n, worker) in lane_workers(idx, &env).into_iter().enumerate() {
                    let mut worker = worker;
                    if worker.is_empty() || worker.contains('<') {
                        worker = io.text(
                            &format!(
                                "Old lane {} worker {} fabric IP: ",
                                container_grep(idx),
                                n + 1
                            ),
                            "",
                        )?;
                    }
                    if worker.is_empty() || worker.contains('<') {
                        io.err("Old lane worker address is missing — boot aborted");
                        return Ok(Err(()));
                    }
                    workers.insert(worker);
                }
                checked_lanes.insert(idx);
            }
            let pending: Vec<String> = workers.difference(&checked_workers).cloned().collect();
            if pending.is_empty() {
                break;
            }
            for worker in pending {
                if worker.is_empty() || worker.contains('<') {
                    io.err("Worker address is missing — boot aborted");
                    return Ok(Err(()));
                }
                let ranks = detect_current_lanes(values, ssh_host, Some(&worker))?;
                old_lanes.extend(
                    ranks
                        .iter()
                        .filter(|(i, _)| *i != lane_idx)
                        .map(|(i, _)| *i),
                );
                cmds.extend(park_commands(
                    lane_idx,
                    &ranks,
                    values,
                    ssh_host,
                    Some(&worker),
                ));
                checked_workers.insert(worker);
            }
        }
        Ok(Ok((old_lanes, cmds)))
    })();
    let (old_lanes, cmds) = match collected {
        Ok(Ok(v)) => v,
        Ok(Err(())) => return Ok(false),
        Err(e) if e.is_oserror() || e.kind() == "RuntimeError" => {
            io.err(&e.text());
            return Ok(false);
        }
        Err(e) => return Err(e),
    };
    if cmds.is_empty() {
        return Ok(true);
    }
    for idx in &old_lanes {
        io.warn(&format!("Current lane: {}", lanes()[*idx].name));
        let boot = boot_command(*idx, values, ssh_host)?;
        io.info(&format!(
            "To relaunch later (after parking the new lane): $ {}",
            pycompat::shlex::join(&boot.1)
        ));
    }
    for (desc, argv) in &cmds {
        io.info(&format!("{desc}: $ {}", pycompat::shlex::join(argv)));
    }
    if !io.confirm(
        "Park these containers? This stops serving and removes them before boot.",
        false,
    )? {
        io.warn("parking declined — boot aborted");
        return Ok(false);
    }
    for (desc, argv) in &cmds {
        io.info(desc);
        let rc = pyrt::call(argv)?;
        if rc != 0 {
            io.err(&format!("parking FAILED ({rc}) — boot aborted"));
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn remote_preflight(
    io: &mut dyn Io,
    lane_idx: usize,
    values: &Values,
    ssh_host: &str,
) -> PyResult<bool> {
    use md5::{Digest, Md5};
    if g().demo {
        return Ok(false);
    }
    let user = user_of(values);
    let target = format!("{user}@{ssh_host}");
    let dm = deploy_map(lane_idx)?;
    let sums: Vec<String> = dm
        .iter()
        .map(|(_, r)| format!("md5sum {r} 2>/dev/null || echo MISSING {r};"))
        .collect();
    let probe = format!(
        "docker ps --format '{{{{.Names}}}}' || exit 1; echo CONTAINER_STATUS_END; {}",
        sums.join(" ")
    );
    io.info(&format!(
        "$ ssh {target} '<container status + file checksums>'"
    ));
    let r = pyrt::run(&[
        "ssh".into(),
        "-o".into(),
        "BatchMode=yes".into(),
        "-o".into(),
        "ConnectTimeout=8".into(),
        target.clone(),
        probe,
    ])?;
    if r.returncode != 0 {
        io.err(&format!("ssh failed ({}) — cannot preflight", r.returncode));
        return Ok(false);
    }
    let status_part = r.stdout.split("CONTAINER_STATUS_END").next().unwrap_or("");
    let running = current_lanes(status_part)
        .iter()
        .any(|(i, _)| *i == lane_idx);
    let mut remote_md5: HashMap<String, Option<String>> = HashMap::new();
    for line in pyrt::splitlines(&r.stdout, false) {
        let parts = pyrt::split_ws(line);
        if parts.len() == 2 && parts[0] == "MISSING" {
            remote_md5.insert(parts[1].to_string(), None);
        } else if parts.len() == 2 && clen(parts[0]) == 32 {
            remote_md5.insert(parts[1].to_string(), Some(parts[0].to_string()));
        }
    }
    let mut deploy: Vec<(String, String)> = dm
        .iter()
        .map(|(l, r)| (l.to_string(), r.to_string()))
        .collect();
    if let Some((l, r)) = vector_paths(lane_idx)?
        && pyrt::exists(&l)
    {
        deploy.push((l, r));
    }
    let mut all_match = true;
    for (local, remote) in &deploy {
        let lp = if pyrt::isabs(local) {
            local.clone()
        } else {
            join(&g().here, local)
        };
        let lm = if pyrt::exists(&lp) {
            let bytes = std::fs::read(&lp).map_err(|e| pyrt::os_error(&e, Some(&lp)))?;
            Some(
                Md5::digest(&bytes)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>(),
            )
        } else {
            None
        };
        match remote_md5.get(remote).cloned().flatten() {
            None => {
                io.warn(&format!("  {remote}: missing on remote"));
                all_match = false;
            }
            Some(rm) if lm.as_deref() != Some(rm.as_str()) => {
                io.warn(&format!("  {remote}: differs from local"));
                all_match = false;
            }
            Some(_) => io.ok(&format!("  {remote}: in sync")),
        }
    }
    if running {
        io.ok("  container: running");
    } else {
        io.warn("  container: not running");
    }
    Ok(all_match && running)
}

pub fn steer_hook_remote_check(
    io: &mut dyn Io,
    lane_idx: usize,
    values: &Values,
    ssh_host: &str,
) -> PyResult<bool> {
    let lane = &lanes()[lane_idx];
    let Some(hook) = lane.steer_hook.filter(|h| !h.is_empty()) else {
        return Ok(true);
    };
    let env = lane_env(lane_idx, values)?;
    let path = get(&env, lane.steer_key).unwrap_or("");
    if path.is_empty() {
        return Ok(true);
    }
    let hf_cache = match truthy(&env, "HF_CACHE") {
        Some(h) => h.to_string(),
        None => format!(
            "/home/{}/.cache/huggingface",
            values.get("user").map(|s| s.as_str()).unwrap_or("")
        ),
    };
    let remote_path = path.replacen("/cache/huggingface", &hf_cache, 1);
    let target = format!("{}@{ssh_host}", user_of(values));
    let probe = format!(
        "head -c 1000000 {} 2>/dev/null | strings | grep -A1 -m1 '^glp.hook_point$' | tail -1",
        pycompat::shlex::quote(&remote_path)
    );
    io.info(&format!(
        "$ ssh {target} '<read glp.hook_point from the steering vector>'"
    ));
    let r = pyrt::run(&[
        "ssh".into(),
        "-o".into(),
        "BatchMode=yes".into(),
        "-o".into(),
        "ConnectTimeout=8".into(),
        target,
        probe,
    ])?;
    let found = pyrt::strip(&r.stdout).to_string();
    if found.is_empty() {
        io.warn(&format!(
            "  steering vector: could not read glp.hook_point on the node ({remote_path}) — the boot hotfix fails closed on a mismatch"
        ));
        return Ok(true);
    }
    if found != hook {
        io.err(&format!(
            "  steering vector declares glp.hook_point={} but this lane's hotfix enforces {} — boot would crash-loop. Fix {} in the env before deploying.",
            pycompat::str_repr(&found),
            pycompat::str_repr(hook),
            lane.steer_key
        ));
        return Ok(false);
    }
    io.ok(&format!(
        "  steering vector hook_point={found} — matches the lane's enforced site"
    ));
    Ok(true)
}

pub fn boot_command(lane_idx: usize, values: &Values, ssh_host: Option<&str>) -> PyResult<Step> {
    if g().demo {
        return Ok(("demo: boot skipped".into(), vec!["true".into()]));
    }
    deploy_commands(lane_idx, values, ssh_host)?
        .pop()
        .ok_or_else(|| PyExc::new("IndexError", "list index out of range"))
}

/// Python `str()` of a JSON value from `json.load`.
pub fn py_str(v: &PyJson) -> String {
    match v {
        PyJson::Str(s) => s.clone(),
        other => py_repr(other),
    }
}

fn py_repr(v: &PyJson) -> String {
    match v {
        PyJson::Null => "None".into(),
        PyJson::Bool(b) => if *b { "True" } else { "False" }.into(),
        PyJson::Int(i) => i.to_string(),
        PyJson::BigInt(t) => t.clone(),
        PyJson::Float(f) => pycompat::fmt::float_repr(*f),
        PyJson::Str(s) => pycompat::str_repr(s),
        PyJson::List(a) => format!("[{}]", a.iter().map(py_repr).collect::<Vec<_>>().join(", ")),
        PyJson::Dict(o) => format!(
            "{{{}}}",
            o.iter()
                .map(|(k, v)| format!("{}: {}", pycompat::str_repr(k), py_repr(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn type_name(v: &PyJson) -> &'static str {
    match v {
        PyJson::Null => "NoneType",
        PyJson::Bool(_) => "bool",
        PyJson::Float(_) => "float",
        PyJson::Int(_) | PyJson::BigInt(_) => "int",
        PyJson::Str(_) => "str",
        PyJson::List(_) => "list",
        PyJson::Dict(_) => "dict",
    }
}

/// `json.load(response)`: `json.loads(bytes)` decodes with `detect_encoding` and
/// `surrogatepass`, then parses (big ints, NaN, lone surrogates and the depth limit as
/// CPython has them). `Err` is `str(exception)`.
fn load_json(body: &[u8]) -> Result<PyJson, String> {
    let text = pycompat::codecs::json_bytes_decode(body)?;
    pycompat::json::loads_py(&text)
}

/// `[m["id"] for m in data.get("data", [])]`, with the str() of what it raises.
fn model_ids(data: &PyJson) -> Result<Vec<PyJson>, String> {
    let PyJson::Dict(o) = data else {
        return Err(format!(
            "'{}' object has no attribute 'get'",
            type_name(data)
        ));
    };
    let list: Vec<PyJson> = match data.get("data") {
        None => return Ok(Vec::new()),
        Some(PyJson::List(a)) => a.clone(),
        Some(PyJson::Dict(m)) => m.iter().map(|(k, _)| PyJson::Str(k.clone())).collect(),
        Some(PyJson::Str(s)) => s.chars().map(|c| PyJson::Str(c.to_string())).collect(),
        Some(other) => return Err(format!("'{}' object is not iterable", type_name(other))),
    };
    let _ = o;
    let mut ids = Vec::new();
    for m in &list {
        match m {
            PyJson::Dict(_) => match m.get("id") {
                Some(id) => ids.push(id.clone()),
                None => return Err("'id'".into()),
            },
            PyJson::Str(_) => return Err("string indices must be integers, not 'str'".into()),
            PyJson::List(_) => {
                return Err("list indices must be integers or slices, not str".into());
            }
            other => {
                return Err(format!(
                    "'{}' object is not subscriptable",
                    type_name(other)
                ));
            }
        }
    }
    Ok(ids)
}

pub fn probe_models(base: &str) -> (Option<Vec<PyJson>>, Option<String>) {
    if g().demo {
        return (Some(vec![PyJson::Str(DEFAULT_MODEL.into())]), None);
    }
    let url = format!("{}/models", base.trim_end_matches('/'));
    match pycompat::urllib::urlopen(&url, 10.0)
        .map_err(|e| e.msg)
        .and_then(|b| load_json(&b))
        .and_then(|d| model_ids(&d))
    {
        Ok(ids) => (Some(ids), None),
        Err(e) => (None, Some(e)),
    }
}

fn ids_contain(ids: &[PyJson], want: &str) -> bool {
    ids.iter().any(|v| matches!(v, PyJson::Str(s) if s == want))
}

pub fn probe_generation(base: &str, model: &str) -> (Option<String>, Option<String>) {
    if g().demo {
        return (Some("pong".into()), None);
    }
    let payload = serde_json::json!({
        "model": model,
        "messages": [{"role": "user", "content": "Reply with exactly: pong"}],
        "max_tokens": 1024,
        "temperature": 0,
    });
    let body = pycompat::json::dumps(&payload, None);
    let url = format!("{}/chat/completions", base.trim_end_matches('/'));
    let r = pycompat::urllib::urlopen_request(
        &url,
        Some(body.as_bytes()),
        &[("Content-Type", "application/json")],
        180.0,
    )
    .map_err(|e| e.msg)
    .and_then(|b| load_json(&b));
    let data = match r {
        Ok(d) => d,
        Err(e) => return (None, Some(e)),
    };
    let choice0 = match data.get("choices") {
        Some(PyJson::List(a)) => match a.first() {
            Some(c) => c.clone(),
            None => return (None, Some("list index out of range".into())),
        },
        Some(_) => return (None, Some("0".into())),
        None => return (None, Some("'choices'".into())),
    };
    let message = match choice0.get("message") {
        Some(m) => m.clone(),
        None => return (None, Some("'message'".into())),
    };
    let content = match message.get("content") {
        Some(PyJson::Str(s)) => pyrt::strip(s).to_string(),
        Some(PyJson::Null) | None => String::new(),
        Some(other) if !py_truthy(other) => String::new(),
        Some(other) => {
            return (
                None,
                Some(format!(
                    "'{}' object has no attribute 'strip'",
                    type_name(other)
                )),
            );
        }
    };
    if content.is_empty() {
        if matches!(choice0.get("finish_reason"), Some(PyJson::Str(s)) if s == "length") {
            return (None, Some("generation exhausted its output budget before answering; retry with a larger budget".into()));
        }
        return (None, Some("generation returned no answer".into()));
    }
    (Some(content), None)
}

/// `bool(x)` of a JSON value.
fn py_truthy(v: &PyJson) -> bool {
    match v {
        PyJson::Null => false,
        PyJson::Bool(b) => *b,
        PyJson::Int(i) => *i != 0,
        PyJson::BigInt(_) => true,
        PyJson::Float(f) => *f != 0.0,
        PyJson::Str(s) => !s.is_empty(),
        PyJson::List(a) => !a.is_empty(),
        PyJson::Dict(d) => !d.is_empty(),
    }
}

/// An int from `json.load` (bool counts, as `isinstance(True, int)` does). `v` saturates
/// at the `i64` bounds; `text` keeps the exact digits of a value past them.
#[derive(Clone, Debug)]
pub struct PyInt {
    pub v: i64,
    pub is_bool: bool,
    pub text: Option<String>,
}

impl PyInt {
    pub fn int(v: i64) -> Self {
        PyInt {
            v,
            is_bool: false,
            text: None,
        }
    }
    /// `str(n)`
    pub fn str(&self) -> String {
        if self.is_bool {
            if self.v != 0 { "True" } else { "False" }.into()
        } else if let Some(t) = &self.text {
            t.clone()
        } else {
            self.v.to_string()
        }
    }
    /// `f"{n:,}"`
    pub fn commas(&self) -> String {
        match &self.text {
            Some(t) => {
                let (sign, digits) = t.strip_prefix('-').map_or(("", t.as_str()), |d| ("-", d));
                let mut out = String::new();
                for (i, c) in digits.chars().enumerate() {
                    if i > 0 && (digits.len() - i) % 3 == 0 {
                        out.push(',');
                    }
                    out.push(c);
                }
                format!("{sign}{out}")
            }
            None => pycompat::fmt::format_int(",", self.v),
        }
    }
}

pub fn served_context(base: &str, model: &str) -> Option<PyInt> {
    if g().demo {
        return None;
    }
    let url = format!("{}/models", base.trim_end_matches('/'));
    let data = pycompat::urllib::urlopen(&url, 10.0)
        .map_err(|e| e.msg)
        .and_then(|b| load_json(&b))
        .ok()?;
    let PyJson::Dict(_) = &data else { return None };
    let entries: Vec<PyJson> = match data.get("data") {
        None => return None,
        Some(PyJson::List(a)) => a.clone(),
        Some(_) => return None,
    };
    for entry in &entries {
        let PyJson::Dict(_) = entry else { return None };
        let value = entry.get("max_model_len");
        if matches!(entry.get("id"), Some(PyJson::Str(s)) if s == model) {
            match value {
                Some(PyJson::Int(i)) if *i > 0 => {
                    return Some(match i64::try_from(*i) {
                        Ok(v) => PyInt::int(v),
                        Err(_) => PyInt {
                            v: i64::MAX,
                            is_bool: false,
                            text: Some(i.to_string()),
                        },
                    });
                }
                Some(PyJson::BigInt(t)) if !t.starts_with('-') => {
                    return Some(PyInt {
                        v: i64::MAX,
                        is_bool: false,
                        text: Some(t.clone()),
                    });
                }
                Some(PyJson::Bool(true)) => {
                    return Some(PyInt {
                        v: 1,
                        is_bool: true,
                        text: None,
                    });
                }
                _ => {}
            }
        }
    }
    None
}

pub fn yaml_block(text: &str, key: &str, indent: usize) -> Option<(usize, usize)> {
    let pat = format!(
        r"(?m)^{}{}:[^\n]*(?:\n|$)",
        " ".repeat(indent),
        regex::escape(key)
    );
    let m = rx(&pat).find(text)?;
    let mut end = m.end();
    let mut pos = m.end();
    for line in pyrt::splitlines(&text[pos..], true) {
        let content = !pyrt::strip(line).is_empty() && !pyrt::lstrip(line).starts_with('#');
        if content && line.len() - line.trim_start_matches(' ').len() <= indent {
            break;
        }
        pos += line.len();
        if content {
            end = pos;
        }
    }
    Some((m.start(), end))
}

pub fn url_host(host: &str) -> String {
    let host = if host.is_empty() { "localhost" } else { host };
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

pub fn render_provider(head_host: &str) -> PyResult<String> {
    let text = pyrt::read_text(&join(
        &join(&join(&g().here, "tests"), "smoke"),
        "models.yml",
    ))?;
    let body = match yaml_block(&text, "providers", 0) {
        Some((s, e)) => text[s..e].to_string(),
        None => String::new(),
    };
    let Some((s, e)) = yaml_block(&body, PROVIDER, 2) else {
        return Err(PyExc::value_error(format!(
            "tests/smoke/models.yml has no '{PROVIDER}' provider"
        )));
    };
    let host = url_host(head_host);
    Ok(rx(r"(?m)^( +baseUrl:[^\n]*)")
        .replace_all(&body[s..e], |c: &regex::Captures| {
            c[0].replace("localhost", &host)
        })
        .into_owned())
}

pub struct Profile {
    pub context_length: i64,
    pub max_tokens: i64,
    pub supports_tools: bool,
}

pub fn model_profile(model: &str) -> PyResult<Profile> {
    let text = render_provider("localhost")?;
    let splitter = rx(r"(?m)^      - id: +");
    for entry in splitter.split(&text).skip(1) {
        let (name, body) = entry.split_once('\n').unwrap_or((entry, ""));
        if pyrt::strip(name) != model {
            continue;
        }
        let integer = |key: &str, default: i64| -> PyResult<i64> {
            match rx(&format!(r"(?m)^        {key}: +(\d+)")).captures(body) {
                Some(c) => c[1].parse::<i64>().map_err(|_| {
                    PyExc::value_error(format!(
                        "invalid literal for int() with base 10: {}",
                        pycompat::str_repr(&c[1])
                    ))
                }),
                None => Ok(default),
            }
        };
        return Ok(Profile {
            context_length: integer("contextWindow", 65536)?,
            max_tokens: integer("maxTokens", 8192)?,
            supports_tools: !rx(r"(?m)^        supportsTools: +false\b").is_match(body),
        });
    }
    Ok(Profile {
        context_length: 65536,
        max_tokens: 8192,
        supports_tools: true,
    })
}

pub fn install_provider(
    head_host: &str,
    model: Option<&str>,
    context_length: Option<PyInt>,
    base_url: Option<&str>,
) -> PyResult<String> {
    if g().demo {
        return Ok(format!(
            "demo: configured omp '{PROVIDER}' provider (all local lanes)"
        ));
    }
    let mut block = render_provider(head_host)?;
    if let Some(model) = model.filter(|m| !m.is_empty()) {
        let start = rx(&format!(r"(?m)^      - id: +{}\n", regex::escape(model)));
        if let Some(m) = start.find(&block) {
            let next = rx(r"(?m)^      - id:");
            let stop = next
                .find_at(&block, m.end())
                .map(|n| n.start())
                .unwrap_or(block.len());
            let mut entry = block[m.start()..stop].to_string();
            if let Some(ctx) = context_length.filter(|c| c.v != 0) {
                let limit = PyInt::int(
                    model_profile(model)?
                        .max_tokens
                        .min((ctx.v.div_euclid(4)).max(1)),
                );
                for (key, value) in [("contextWindow", ctx), ("maxTokens", limit)] {
                    entry = rx(&format!(r"(?m)^(        {key}: +)\d+"))
                        .replace_all(&entry, |c: &regex::Captures| {
                            format!("{}{}", &c[1], value.str())
                        })
                        .into_owned();
                }
            }
            if let Some(b) = base_url.filter(|b| !b.is_empty()) {
                let line = format!(
                    "        baseUrl: {}",
                    pycompat::json::dumps(&Value::String(b.to_string()), None)
                );
                entry = rx(r"(?m)^        baseUrl:.*$")
                    .replace_all(&entry, NoExpand(&line))
                    .into_owned();
            }
            block = format!("{}{entry}{}", &block[..m.start()], &block[stop..]);
        }
    }
    let path = &g().omp_models;
    let mut existing = String::new();
    if pyrt::exists(path) {
        existing = pyrt::read_text(path)?;
        pyrt::copy(path, &format!("{path}.bak"))?;
    }
    let text = match yaml_block(&existing, "providers", 0) {
        Some((start, end)) => {
            let mut body = existing[start..end].to_string();
            match yaml_block(&body, PROVIDER, 2) {
                Some((os, oe)) => body = format!("{}{block}{}", &body[..os], &body[oe..]),
                None => body = format!("{}\n{block}", body.trim_end_matches('\n')),
            }
            format!("{}{body}{}", &existing[..start], &existing[end..])
        }
        None => {
            let mut t = existing.clone();
            if !existing.is_empty() && !existing.ends_with('\n') {
                t.push('\n');
            }
            t.push_str("providers:\n");
            t.push_str(&block);
            t
        }
    };
    pyrt::makedirs(&pyrt::dirname(path))?;
    pyrt::write_text(path, &text)?;
    Ok(format!(
        "configured provider '{PROVIDER}' in {path} (all local lanes)"
    ))
}

pub fn install_hermes(
    head_host: &str,
    model: &str,
    context_length: Option<PyInt>,
    base_url: Option<&str>,
) -> PyResult<String> {
    if g().demo {
        return Ok(format!("demo: configured hermes (model {model})"));
    }
    let provider = render_provider("localhost")?;
    let ids: Vec<String> = rx(r"(?m)^      - id: +(\S+)")
        .captures_iter(&provider)
        .map(|c| c[1].to_string())
        .collect();
    let header = format!(
        "{HERMES_MARKER}\n{}",
        ids.iter().map(|i| format!("#   {i}\n")).collect::<String>()
    );
    let path = &g().hermes_config;
    let mut text = String::new();
    if pyrt::exists(path) {
        text = pyrt::read_text(path)?;
        pyrt::copy(path, &format!("{path}.bak"))?;
    }
    text = rx(&format!(
        r"(?m)^{}\n(?:#   [^\n]*\n)*",
        regex::escape(HERMES_MARKER)
    ))
    .replace_all(&text, "")
    .into_owned();
    let block = yaml_block(&text, "model", 0);
    let mut body = match block {
        Some((s, e)) => text[s..e].to_string(),
        None => "model:\n".to_string(),
    };
    let indent = rx(r"(?m)^( +)[^ #\n][^\n]*:")
        .captures_iter(&body)
        .map(|c| c[1].len())
        .min()
        .unwrap_or(2);
    let profile = model_profile(model)?;
    let context_length = context_length
        .filter(|c| c.v != 0)
        .unwrap_or(PyInt::int(profile.context_length));
    let base = match base_url.filter(|b| !b.is_empty()) {
        Some(b) => b.to_string(),
        None => format!("http://{}:8000/v1", url_host(head_host)),
    };
    let settings: [(&str, String); 5] = [
        (
            "default",
            pycompat::json::dumps(&Value::String(model.to_string()), None),
        ),
        ("provider", "custom".into()),
        (
            "base_url",
            pycompat::json::dumps(&Value::String(base), None),
        ),
        ("context_length", context_length.str()),
        (
            "max_tokens",
            profile
                .max_tokens
                .min(context_length.v.div_euclid(4).max(1))
                .to_string(),
        ),
    ];
    if !rx(r"^model:[ \t]*(?:#[^\n]*)?(?:\n|$)").is_match(&body) {
        body = rx(r"^model:[^\n]*(?:\n|$)")
            .replacen(&body, 1, "model:\n")
            .into_owned();
    }
    if !body.ends_with('\n') {
        body.push('\n');
    }
    for (key, value) in &settings {
        let entry = format!("{}{key}: {value}\n", " ".repeat(indent));
        match yaml_block(&body, key, indent) {
            Some((s, e)) => body = format!("{}{entry}{}", &body[..s], &body[e..]),
            None => body = format!("{}\n{entry}", body.trim_end_matches('\n')),
        }
    }
    match block {
        Some((s, e)) => text = format!("{}{header}{body}{}", &text[..s], &text[e..]),
        None => {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&header);
            text.push_str(&body);
        }
    }
    pyrt::makedirs(&pyrt::dirname(path))?;
    pyrt::write_text(path, &text)?;
    Ok(format!("configured hermes (model {model}) in {path}"))
}

pub const OMP_EXTRA_ROLES: [&str; 8] = [
    "smol", "slow", "plan", "task", "commit", "tiny", "advisor", "designer",
];

const MODEL_ROLES_RE: &str = r"(?m)^modelRoles:\s*\n(?:[ \t]+\S.*\n?)*";

pub fn read_omp_model_roles() -> PyResult<IndexMap<String, String>> {
    let text = match pyrt::read_text(&g().omp_config) {
        Ok(t) => t,
        Err(e) if e.is_oserror() => return Ok(IndexMap::new()),
        Err(e) => return Err(e),
    };
    let Some(block) = rx(MODEL_ROLES_RE).find(&text) else {
        return Ok(IndexMap::new());
    };
    let mut out = IndexMap::new();
    for c in rx(r"(?m)^\s+(\w+):\s*(\S+)").captures_iter(block.as_str()) {
        out.insert(c[1].to_string(), c[2].to_string());
    }
    Ok(out)
}

pub fn set_omp_model_roles(model: &str, roles: &[String]) -> PyResult<String> {
    let reference = format!("{PROVIDER}/{model}");
    if g().demo {
        return Ok(format!(
            "demo: omp roles {} → '{reference}'",
            roles.join(", ")
        ));
    }
    let path = &g().omp_config;
    let text = match pyrt::read_text(path) {
        Ok(t) => t,
        Err(e) if e.is_oserror() => String::new(),
        Err(e) => return Err(e),
    };
    let block = rx(MODEL_ROLES_RE).find(&text).map(|m| (m.start(), m.end()));
    let mut body = match block {
        Some((s, e)) => text[s..e].to_string(),
        None => "modelRoles:\n".to_string(),
    };
    for role in roles {
        if rx(&format!(r"(?m)^\s+{role}:")).is_match(&body) {
            body = rx(&format!(r"(?m)^(\s+){role}:.*"))
                .replace_all(&body, |c: &regex::Captures| {
                    format!("{}{role}: {reference}", &c[1])
                })
                .into_owned();
        } else {
            body.push_str(&format!("  {role}: {reference}\n"));
        }
    }
    let text = match block {
        Some((s, e)) => format!("{}{body}{}", &text[..s], &text[e..]),
        None => format!(
            "{text}{}{body}",
            if text.is_empty() || text.ends_with('\n') {
                ""
            } else {
                "\n"
            }
        ),
    };
    if pyrt::exists(path) {
        pyrt::copy(path, &format!("{path}.bak"))?;
    }
    pyrt::makedirs(&pyrt::dirname(path))?;
    pyrt::write_text(path, &text)?;
    Ok(format!(
        "omp roles {} → '{reference}' ({path})",
        roles.join(", ")
    ))
}

pub fn prereqs() -> (Option<String>, Option<String>) {
    (pyrt::which("bun"), pyrt::which("omp"))
}

pub fn run_suite(io: &mut dyn Io, base: &str, model: &str) -> PyResult<i32> {
    let dir = join(&join(&g().here, "tests"), "smoke");
    let mut tests: Vec<String> = match std::fs::read_dir(&dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with('0') && n.ends_with(".sh"))
            .map(|n| join(&dir, &n))
            .collect(),
        Err(_) => Vec::new(),
    };
    tests.sort();
    io.info("");
    io.header("endpoint test suite");
    io.info(&"─".repeat(40));
    if g().demo {
        for t in &tests {
            let name = pyrt::basename(t);
            let canned = match name.as_str() {
                "01-endpoint.sh" => format!("PASS: {model} listed at {base}"),
                "02-chat.sh" => "PASS: chat completion returned: pong".into(),
                "03-tool-call.sh" => "PASS: validated 1 get_weather tool call(s)".into(),
                "04-omp-headless.sh" => {
                    format!("PASS: omp agent loop created omp_probe.txt via {PROVIDER}/{model}")
                }
                _ => "PASS: demo".into(),
            };
            io.begin(&format!("… {name} running"));
            io.end(&format!("✓ {name} — {canned}"), "ok");
        }
        io.info(&"─".repeat(40));
        io.ok("all endpoint tests passed");
        return Ok(0);
    }
    let envs = vec![
        ("WEIGHTLESS_BASE_URL".to_string(), base.to_string()),
        ("WEIGHTLESS_MODEL".to_string(), model.to_string()),
        (
            "WEIGHTLESS_OMP_MODEL".to_string(),
            format!("{PROVIDER}/{model}"),
        ),
    ];
    let mut fails = 0;
    for t in &tests {
        let name = pyrt::basename(t);
        io.begin(&format!("… {name} running"));
        let Some(r) = pyrt::run_capture(
            &["bash".into(), t.clone()],
            Some(&envs),
            Some(Duration::from_secs(600)),
        )?
        else {
            io.end(&format!("✗ {name} — timed out after 600s"), "err");
            fails += 1;
            continue;
        };
        let all = format!("{}{}", r.stdout, r.stderr);
        let lines = pyrt::splitlines(pyrt::strip(&all), false);
        let verdict = lines
            .iter()
            .find(|l| l.starts_with("PASS:") || l.starts_with("FAIL:") || l.starts_with("SKIP:"))
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                lines
                    .last()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "(no output)".into())
            });
        if r.returncode == 0 {
            io.end(&format!("✓ {name} — {verdict}"), "ok");
        } else if r.returncode == 2 {
            io.end(&format!("~ {name} — {verdict}"), "warn");
        } else {
            io.end(&format!("✗ {name} — {verdict}"), "err");
            let head = &lines[..lines.len().saturating_sub(1)];
            for l in &head[head.len().saturating_sub(3)..] {
                io.err(&format!("    {l}"));
            }
            fails += 1;
        }
    }
    io.info(&"─".repeat(40));
    if fails > 0 {
        io.err(&format!("{fails} test(s) failed"));
        return Ok(1);
    }
    io.ok("all endpoint tests passed");
    Ok(0)
}

// ---------------------------------------------------------------- IO adapters

pub struct CliIO {
    pub color: bool,
    begin_len: usize,
}

impl CliIO {
    pub fn new() -> Self {
        CliIO {
            color: pyrt::stdout_isatty() && pyrt::env("NO_COLOR").is_none(),
            begin_len: 0,
        }
    }

    fn code(kind: &str) -> &'static str {
        match kind {
            "head" => "\x1b[1;38;5;45m",
            "ok" => "\x1b[38;5;80m",
            "err" => "\x1b[31m",
            "warn" => "\x1b[33m",
            "dim" => "\x1b[2m",
            _ => "\x1b[0m",
        }
    }

    fn _eof(&self) -> PyExc {
        pyrt::flush_out();
        pyrt::eprint("\n(stdin closed — aborting)");
        PyExc::Exit(1)
    }
}

impl Default for CliIO {
    fn default() -> Self {
        Self::new()
    }
}

impl Io for CliIO {
    fn info(&mut self, msg: &str) {
        print(msg);
    }
    fn header(&mut self, msg: &str) {
        print(&self.c("head", msg));
    }
    fn ok(&mut self, msg: &str) {
        print(&self.c("ok", msg));
    }
    fn warn(&mut self, msg: &str) {
        print(&self.c("warn", msg));
    }
    fn err(&mut self, msg: &str) {
        print(&self.c("err", msg));
    }
    fn begin(&mut self, msg: &str) {
        pyrt::write_out(&format!("  {msg}"));
        pyrt::flush_out();
        self.begin_len = clen(msg) + 2;
    }
    fn end(&mut self, msg: &str, kind: &str) {
        let pad = " ".repeat(self.begin_len.saturating_sub(clen(msg) + 2));
        print(&format!("\r  {}{pad}", self.c(kind, msg)));
    }
    fn text(&mut self, prompt: &str, default: &str) -> PyResult<String> {
        let p = if default.is_empty() {
            format!("{prompt}: ")
        } else {
            format!("{prompt} [{default}]: ")
        };
        let Some(s) = pyrt::input(&p) else {
            return Err(self._eof());
        };
        let s = pyrt::strip(&s);
        Ok(if s.is_empty() {
            default.to_string()
        } else {
            s.to_string()
        })
    }
    fn confirm(&mut self, prompt: &str, default: bool) -> PyResult<bool> {
        let hint = if default { "Y/n" } else { "y/N" };
        let enter = if default { "Enter = yes" } else { "Enter = no" };
        loop {
            let Some(s) = pyrt::input(&format!("{prompt} [{hint} — {enter}]: ")) else {
                return Err(self._eof());
            };
            let s = pyrt::strip(&s).to_lowercase();
            if s.is_empty() {
                return Ok(default);
            }
            if matches!(s.as_str(), "y" | "yes" | "n" | "no") {
                return Ok(s == "y" || s == "yes");
            }
            print("  enter yes or no");
        }
    }
    fn menu(
        &mut self,
        title: &str,
        items: &[String],
        _idle: bool,
        preselect: usize,
    ) -> PyResult<usize> {
        print(&self.c("head", title));
        for (i, label) in items.iter().enumerate() {
            let mark = if i == preselect { "›" } else { " " };
            print(&format!(
                " {mark} {} {label}",
                self.c("head", &format!("{})", i + 1))
            ));
        }
        loop {
            let Some(s) = pyrt::input("> ") else {
                return Err(self._eof());
            };
            let s = pyrt::strip(&s);
            if s.is_empty() {
                return Ok(preselect);
            }
            if pyrt::isdigit(s) {
                let n = pyrt::int_of_digits(s).map_err(|e| {
                    e.frame(setup_frame(
                        1650,
                        "menu",
                        "    if s.isdigit() and 1 <= int(s) <= len(items):\n                            ~~~^^^\n",
                    ))
                })?;
                if let Some(n) = n.filter(|n| (1..=items.len() as u128).contains(n)) {
                    return Ok(n as usize - 1);
                }
            }
            print("  enter a number from the list");
        }
    }
    fn color(&self) -> bool {
        self.color
    }
    fn c(&self, kind: &str, msg: &str) -> String {
        if self.color {
            format!("{}{msg}{}", Self::code(kind), Self::code("reset"))
        } else {
            msg.to_string()
        }
    }
}

// ---------------------------------------------------------------- chains

/// The `structure_test` run shared by lane_chain and quick_serve.
fn run_structure_test(lane: &Lane) -> PyResult<pyrt::Completed> {
    let test = req(lane.structure_test, "structure_test")?;
    pyrt::run(&["python3".into(), join(&g().here, test)])
}

pub fn lane_chain(io: &mut dyn Io, lane_idx: usize) -> PyResult<Option<i32>> {
    let lane = &lanes()[lane_idx];
    if let Some(b) = lane.blocked.filter(|b| !b.is_empty()) {
        io.header(lane.name);
        io.info(&"─".repeat(60));
        io.info(&format!("NOT DEPLOYABLE — {b}"));
        io.info(&format!(
            "See {} for the unblock conditions.",
            lane.blocked_doc.unwrap_or("the lane README")
        ));
        return Ok(Some(0));
    }
    let example = join(&g().here, lane.example);
    let target = join(&g().here, lane.target);
    io.header(lane.name);
    io.info(&"─".repeat(60));

    let saved = read_lane_env()?;
    let mut values = Values::new();
    let worker_re = rx(r"^worker\d*-ip$");
    for p in placeholders(&example)? {
        let (prompt, default) = match placeholder_hint(&p) {
            Some((pr, d)) => (pr.to_string(), d),
            None => (p.replace('-', " "), String::new()),
        };
        let mut default = saved.get(&p).cloned().unwrap_or(default);
        if p == "head-ip" || worker_re.is_match(&p) {
            let v = pick_host(io, &format!("{prompt} ({p})"), &default)?;
            values.insert(p, v);
        } else {
            if p == "hf-cache" {
                let user = values
                    .get("user")
                    .or_else(|| saved.get("user"))
                    .cloned()
                    .unwrap_or_default();
                default = format!("/home/{user}/.cache/huggingface");
            }
            let v = io.text(&format!("{prompt} ({p}): "), &default)?;
            values.insert(p, v);
        }
    }

    let mut steering = false;
    if lane.steering_supported.unwrap_or(true) {
        steering = io.confirm("Enable refusal steering (GLP vector patch)?", true)?;
    } else {
        io.info("The selected launcher does not support steering.");
    }
    let mut steer_mode = None;
    if steering && let Some(modes) = lane.steer_modes.filter(|m| !m.is_empty()) {
        let labels: Vec<String> = modes.iter().map(|(_, d)| d.to_string()).collect();
        let sel = io.menu("Steering mode:", &labels, false, 0)?;
        steer_mode = Some(modes[sel].0);
    }

    let text = render_env(
        &example,
        &values,
        steer_mode,
        steering,
        Some(lane.steer_key),
    )?;
    if g().demo {
        io.info("demo: env generation, steering validation and deployment skipped");
        prepare_assets(io, lane_idx, &values, None)?;
        return tests_chain(io, None, None).map(Some);
    }
    let (env_errors, env_warnings) = validate_lane_env(lane, &text)?;
    for w in &env_warnings {
        io.warn(w);
    }
    for e in &env_errors {
        io.warn(&format!("hardware fit: {e}"));
    }
    if !env_errors.is_empty()
        && !io.confirm(
            "Env fails hardware-fit checks for this lane — write anyway?",
            false,
        )?
    {
        io.warn("not written — fix the flagged values and re-run");
        return Ok(None);
    }
    let mut changed = values
        .iter()
        .any(|(k, v)| saved.get(k).is_some_and(|s| s != v))
        || values.keys().any(|k| !saved.contains_key(k));
    if pyrt::exists(&target) {
        let existing = pyrt::read_text(&target)?;
        let m = rx(&format!(r"(?m)^{}=(\S*)", regex::escape(lane.steer_key))).captures(&existing);
        if m.is_some_and(|c| !c[1].is_empty()) != steering {
            changed = true;
        }
        let m2 = rx(r"(?m)^STEER_MODE=(\w+)").captures(&existing);
        if let (Some(sm), Some(c)) = (steer_mode, m2)
            && &c[1] != sm
        {
            changed = true;
        }
    }
    if pyrt::exists(&target) {
        if !changed {
            io.info("env unchanged — nothing to write");
        } else if io.confirm(&format!("{target} exists — apply your changes?"), true)? {
            pyrt::write_text(&target, &text)?;
            io.ok(&format!("wrote {target}"));
        } else {
            io.warn("your edits were NOT saved — the file on disk still has the old values (it will prefill them again next run)");
        }
    } else {
        pyrt::write_text(&target, &text)?;
        io.ok(&format!("wrote {target}"));
    }

    if steering {
        io.info("validating the steering patch:");
        let r = run_structure_test(lane)?;
        for line in pyrt::splitlines(&format!("{}{}", r.stdout, r.stderr), false) {
            if line.contains("[PASS]") {
                io.ok(pyrt::strip(line));
            } else if line.contains("[FAIL]") {
                io.err(pyrt::strip(line));
            } else if line.contains("[SKIP]") {
                io.warn(pyrt::strip(line));
            } else if !pyrt::strip(line).is_empty() {
                io.info(&format!("  {}", pyrt::strip(line)));
            }
        }
        if r.returncode != 0 && r.returncode != 2 {
            io.err("steering validation failed — do not deploy until this is green");
            return Ok(Some(1));
        }
    }
    let mut ssh_host: Option<String> = None;
    if io.confirm("Deploy to the node(s) over ssh now?", true)? {
        let omp_host = urlparse_hostname(&default_base()?);
        let note = if lane.nodes() > 1 {
            "Head node ssh host"
        } else {
            "Node ssh host"
        };
        let default =
            omp_host.unwrap_or_else(|| values.get("head-ip").cloned().unwrap_or_default());
        let host = pick_host(
            io,
            &format!("{note} (fabric IPs are not routable)"),
            &default,
        )?;
        ssh_host = Some(host.clone());
        if remote_preflight(io, lane_idx, &values, &host)? {
            io.ok("remote is in sync and running — nothing to deploy");
            if !io.confirm("Redeploy and restart anyway?", false)? {
                io.info("deploy skipped");
                return tests_chain(io, Some(&host), Some(lane_idx)).map(Some);
            }
        }
        if !steer_hook_remote_check(io, lane_idx, &values, &host)? {
            return Ok(Some(1));
        }
        if !prepare_assets(io, lane_idx, &values, Some(&host))? {
            return Ok(Some(1));
        }
        let cmds = deploy_commands(lane_idx, &values, Some(&host))?;
        for (i, (desc, argv)) in cmds.iter().enumerate() {
            io.info(&format!("$ {}", argv.join(" ")));
            if !io.confirm(&format!("run: {desc}?"), true)? {
                io.warn("skipped");
                continue;
            }
            let is_last = cmds.last().is_some_and(|l| l.0 == *desc && l.1 == *argv);
            let _ = i;
            if is_last && !park_other_lanes(io, lane_idx, &values, Some(&host))? {
                return Ok(Some(1));
            }
            let rc = pyrt::call(argv)?;
            if rc != 0 {
                io.err(&format!("FAILED ({rc}) — fix and re-run; aborting deploy"));
                return Ok(Some(rc));
            }
        }
    } else {
        io.info("deploy skipped (declined) — nothing was checked remotely. Answer y to preflight first: checksums + container status before anything is touched.");
    }

    let head = ssh_host
        .filter(|h| !h.is_empty())
        .or_else(|| values.get("head-ip").cloned());
    tests_chain(io, head.as_deref(), Some(lane_idx)).map(Some)
}

pub struct ExternalStack {
    pub match_: &'static str,
    pub name: &'static str,
    pub stop: &'static str,
    pub boot: Option<&'static str>,
    pub port: &'static str,
    pub model: &'static str,
}

pub const EXTERNAL_STACKS: [ExternalStack; 1] = [ExternalStack {
    match_: "dsv41-exl3",
    name: "DSV4.1-Flash EXL3 (MiaAI stack)",
    stop: "cd ~/miaai-v41-exl3 && PATH=$HOME/.local/bin:$PATH ./start.sh stop",
    boot: Some("cd ~/miaai-v41-exl3 && PATH=$HOME/.local/bin:$PATH ./start.sh"),
    port: "8888",
    model: "DeepSeek-v4.1-Flash-EXL3",
}];

const WAIT: Duration = Duration::from_secs(45 * 60);

pub fn quick_serve_external(
    io: &mut dyn Io,
    stack: &ExternalStack,
    values: &Values,
    ssh_host: &str,
    skip_wait: bool,
) -> PyResult<i32> {
    io.header(stack.name);
    let names = match _node_container_names(values, Some(ssh_host), None) {
        Ok(n) => n,
        Err(e) if e.kind() == "RuntimeError" => {
            io.err(&e.text());
            return Ok(1);
        }
        Err(e) => {
            return Err(e.frame(setup_frame(
                2034,
                "quick_serve_external",
                "    names = _node_container_names(values, ssh_host)\n",
            )));
        }
    };
    if names.iter().any(|n| n.contains(stack.match_)) {
        io.ok(&format!(
            "{} is already running — nothing to do",
            stack.name
        ));
        return Ok(0);
    }
    for (_, name) in current_lanes(&names.join("\n")) {
        io.info(&format!("park: {name}"));
        if pyrt::call(&node_command(
            values,
            Some(ssh_host),
            &pycompat::shlex::join(&["docker", "rm", "-f", name.as_str()]),
            None,
        ))? != 0
        {
            io.err(&format!("parking FAILED: {name} — switch aborted"));
            return Ok(1);
        }
    }
    let boot = req(stack.boot, "boot")?;
    io.info(&format!("boot: {boot}"));
    if g().demo {
        io.info("demo: boot skipped");
        return Ok(0);
    }
    if pyrt::call(&node_command(values, Some(ssh_host), boot, None))? != 0 {
        io.err("boot FAILED — switch aborted");
        return Ok(1);
    }
    if skip_wait || g().demo {
        io.ok("boot started");
        return Ok(0);
    }
    let base = format!("http://{ssh_host}:{}/v1", stack.port);
    io.info(&format!("waiting for {} on {base} ...", stack.model));
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        let (ids, _) = probe_models(&base);
        if let Some(ids) = ids
            && !ids.is_empty()
            && ids_contain(&ids, stack.model)
        {
            io.ok(&format!("serving {} on {base}", stack.model));
            return Ok(0);
        }
        std::thread::sleep(Duration::from_secs(20));
    }
    io.err("endpoint did not come up within 45 min");
    Ok(1)
}

pub fn _node_container_names(
    values: &Values,
    ssh_host: Option<&str>,
    worker: Option<&str>,
) -> PyResult<Vec<String>> {
    if g().demo {
        return Ok(Vec::new());
    }
    let argv = node_command(values, ssh_host, "docker ps --format '{{.Names}}'", worker);
    let r = pyrt::run(&argv).map_err(|e| {
        e.frame(setup_frame(
            2074,
            "_node_container_names",
            "    r = subprocess.run(argv, capture_output=True, text=True)\n",
        ))
    })?;
    if r.returncode != 0 {
        let at = worker
            .filter(|w| !w.is_empty())
            .or(ssh_host)
            .unwrap_or("None");
        return Err(PyExc::new(
            "RuntimeError",
            format!("cannot list containers on {at} (exit {})", r.returncode),
        ));
    }
    Ok(pyrt::splitlines(&r.stdout, false)
        .into_iter()
        .map(pyrt::strip)
        .filter(|n| !n.is_empty())
        .map(String::from)
        .collect())
}

pub fn install_watchdog_remote(values: &Values, ssh_host: &str) -> PyResult<i32> {
    let mut staged = Vec::new();
    for name in ["lane_watchdog.py", "lane-autostart.sh"] {
        let path = join(&join(&g().here, "scripts"), name);
        let bytes = std::fs::read(&path).map_err(|e| pyrt::os_error(&e, Some(&path)))?;
        let payload = base64::engine::general_purpose::STANDARD.encode(bytes);
        let dest = if name.ends_with(".py") {
            "weightless-lane-watchdog.py"
        } else {
            name
        };
        staged.push(format!("echo {payload} | base64 -d > ~/.local/bin/{dest}"));
    }
    let cmd = format!(
        "mkdir -p ~/.local/bin && {} && chmod +x ~/.local/bin/weightless-lane-watchdog.py ~/.local/bin/lane-autostart.sh && python3 ~/.local/bin/weightless-lane-watchdog.py --install",
        staged.join(" && ")
    );
    pyrt::call(&node_command(values, Some(ssh_host), &cmd, None))
}

pub fn configure_serve_clients(
    io: &mut dyn Io,
    base: &str,
    model: &str,
    values: Option<&Values>,
    ssh_host: Option<&str>,
    lane_key: Option<&str>,
) -> PyResult<()> {
    let host = urlparse_hostname(base).unwrap_or_else(|| "localhost".into());
    let context_length = served_context(base, model);
    match install_provider(&host, Some(model), context_length.clone(), Some(base)) {
        Ok(m) => io.ok(&m),
        Err(e) if e.is_exception() => io.warn(&format!("omp client config skipped: {}", e.text())),
        Err(e) => return Err(e),
    }
    match install_hermes(&host, model, context_length.clone(), Some(base)) {
        Ok(m) => io.ok(&m),
        Err(e) if e.is_exception() => {
            io.warn(&format!("hermes client config skipped: {}", e.text()))
        }
        Err(e) => return Err(e),
    }
    let values = values.filter(|v| !v.is_empty());
    let ssh_host = ssh_host.filter(|h| !h.is_empty());
    if let (Some(values), Some(ssh_host), Some(ctx)) =
        (values, ssh_host, context_length.filter(|c| c.v != 0))
    {
        let c = ctx.str();
        let remote = format!(
            "test -f ~/.hermes/config.yaml || exit 0; cp ~/.hermes/config.yaml ~/.hermes/config.yaml.bak-serve 2>/dev/null; sed -i 's/^  default: .*/  default: {model}/; s/^  context_length: .*/  context_length: {c}/; s/^    model: .*/    model: {model}/' ~/.hermes/config.yaml; grep -q '      - {model}' ~/.hermes/config.yaml || sed -i '/^    models:$/a\\      - {model}' ~/.hermes/config.yaml; rm -f ~/.hermes/provider_models_cache.json; systemctl --user is-active --quiet hermes-gateway && systemctl --user restart hermes-gateway || true"
        );
        if pyrt::call(&node_command(values, Some(ssh_host), &remote, None))? == 0 {
            io.ok(&format!(
                "hermes on {ssh_host} set to {model} ({} ctx)",
                ctx.commas()
            ));
        } else {
            io.warn(&format!("hermes config on {ssh_host} not updated"));
        }
    }
    if let (Some(values), Some(ssh_host)) = (values, ssh_host) {
        let mut steps = Vec::new();
        if let Some(k) = lane_key.filter(|k| !k.is_empty()) {
            steps.push(format!("echo {k} > ~/current-lane"));
        }
        steps.push("rm -f ~/.cache/weightless/lane-switch.lock".to_string());
        let cmd = format!("mkdir -p ~/.cache/weightless && {}", steps.join(" && "));
        if pyrt::call(&node_command(values, Some(ssh_host), &cmd, None))? != 0 {
            io.warn("current-lane / switch-lock update failed on the head");
        }
        match install_watchdog_remote(values, ssh_host) {
            Ok(0) => io.ok(&format!("lane watchdog armed on {ssh_host}")),
            Ok(_) => {}
            Err(e) if e.is_exception() => {
                io.warn(&format!("lane watchdog install skipped: {}", e.text()))
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// A traceback entry for a line of setup.py.
fn setup_frame(line: u32, func: &str, text: &str) -> String {
    format!(
        "  File \"{}\", line {line}, in {func}\n{text}",
        join(&g().here, "setup.py")
    )
}

/// shlex.split's frames above `read_token` (CPython 3.14's stdlib, at the path
/// the cases were recorded with).
const SHLEX_SPLIT_FRAMES: &str = "  File \"/usr/lib/python3.14/shlex.py\", line 312, in split\n    return list(lex)\n  File \"/usr/lib/python3.14/shlex.py\", line 299, in __next__\n    token = self.get_token()\n  File \"/usr/lib/python3.14/shlex.py\", line 107, in get_token\n    raw = self.read_token()\n";

fn frame_quick_serve(line: u32, text: &str) -> String {
    format!(
        "  File \"{}\", line {line}, in quick_serve\n{text}",
        join(&g().here, "setup.py")
    )
}

pub fn quick_serve(
    io: &mut dyn Io,
    lane_arg: &str,
    skip_assets: bool,
    skip_wait: bool,
) -> PyResult<i32> {
    if lane_arg.is_empty() {
        for (i, lane) in lanes().iter().enumerate() {
            io.info(&format!("  {i}: {}", lane.name));
        }
        for stack in &EXTERNAL_STACKS {
            if stack.boot.is_some() {
                io.info(&format!("  ext: {}", stack.name));
            }
        }
        io.err("usage: setup.py serve <lane index or name substring>");
        return Ok(2);
    }
    let values = read_lane_env()
        .map_err(|e| e.frame(frame_quick_serve(2176, "    values = read_lane_env()\n")))?;
    let base0 = default_base().map_err(|e| {
        e.frame(frame_quick_serve(
            2177,
            "    ssh_host = (urllib.parse.urlparse(default_base()).hostname\n                                      ~~~~~~~~~~~~^^\n",
        ))
    })?;
    let ssh_host = urlparse_hostname(&base0)
        .filter(|h| !h.is_empty())
        .or_else(|| values.get("lan-ip").filter(|v| !v.is_empty()).cloned())
        .or_else(|| values.get("head-ip").filter(|v| !v.is_empty()).cloned());
    let arg_lower = lane_arg.to_lowercase();
    let mut matches: Vec<usize> = lanes()
        .iter()
        .enumerate()
        .filter(|(i, lane)| {
            lane_arg == i.to_string() || lane.name.to_lowercase().contains(&arg_lower)
        })
        .map(|(i, _)| i)
        .collect();
    if matches.len() > 1 && pyrt::isdigit(lane_arg) {
        matches.retain(|i| lane_arg == i.to_string());
    }
    if matches.is_empty() {
        let stacks: Vec<&ExternalStack> = EXTERNAL_STACKS
            .iter()
            .filter(|s| {
                s.boot.is_some()
                    && (s.name.to_lowercase().contains(&arg_lower) || s.match_.contains(&arg_lower))
            })
            .collect();
        if !stacks.is_empty() {
            if stacks.len() > 1 {
                for stack in &stacks {
                    io.info(&format!("  {}", stack.name));
                }
                io.err(&format!("{} is ambiguous", pycompat::str_repr(lane_arg)));
                return Ok(2);
            }
            let Some(host) = ssh_host.as_deref() else {
                io.err("no ssh host for the head node — run the wizard once first");
                return Ok(1);
            };
            return quick_serve_external(io, stacks[0], &values, host, skip_wait).map_err(|e| {
                e.frame(frame_quick_serve(
                    2199,
                    "    return quick_serve_external(io, stacks[0], values, ssh_host, skip_wait)\n",
                ))
            });
        }
        io.err(&format!(
            "no lane matches {} — run without arguments to list",
            pycompat::str_repr(lane_arg)
        ));
        return Ok(2);
    }
    if matches.len() > 1 {
        for i in &matches {
            io.info(&format!("  {i}: {}", lanes()[*i].name));
        }
        io.err(&format!("{} is ambiguous", pycompat::str_repr(lane_arg)));
        return Ok(2);
    }
    let lane_idx = matches[0];
    let lane = &lanes()[lane_idx];
    if let Some(b) = lane.blocked.filter(|b| !b.is_empty()) {
        io.err(&format!("NOT DEPLOYABLE — {b}"));
        return Ok(1);
    }
    if !pyrt::exists(&join(&g().here, lane.target)) {
        io.err(&format!(
            "no saved env at {} — run the wizard once first",
            lane.target
        ));
        return Ok(1);
    }
    io.header(lane.name);

    let env = lane_env(lane_idx, &values).map_err(|e| {
        e.frame(frame_quick_serve(
            2220,
            "    env = lane_env(lane_idx, values)\n",
        ))
    })?;
    let Some(ssh_host) = ssh_host else {
        io.err("no ssh host for the head node — run the wizard once first");
        return Ok(1);
    };
    let ssh_host = ssh_host.as_str();

    let steering = lane.steering_supported.unwrap_or(true)
        && !get(&env, lane.steer_key).unwrap_or("").is_empty();
    if steering && lane.structure_test.is_some_and(|t| !t.is_empty()) {
        io.info("validating the steering patch:");
        let r = run_structure_test(lane)?;
        for line in pyrt::splitlines(&format!("{}{}", r.stdout, r.stderr), false) {
            if line.contains("[FAIL]") {
                io.err(pyrt::strip(line));
            }
        }
        if r.returncode != 0 && r.returncode != 2 {
            io.err("steering validation failed — not switching");
            return Ok(1);
        }
        io.ok("steering patch structure green");
    }

    let mut nodes: Vec<Option<String>> = vec![None];
    nodes.extend(lane_workers(lane_idx, &env).into_iter().map(Some));
    let mut names_by_node: Vec<(Option<String>, Vec<String>)> = Vec::new();
    for w in &nodes {
        match _node_container_names(&values, Some(ssh_host), w.as_deref()) {
            Ok(n) => {
                if let Some(e) = names_by_node.iter_mut().find(|(k, _)| k == w) {
                    e.1 = n;
                } else {
                    names_by_node.push((w.clone(), n));
                }
            }
            Err(e) if e.kind() == "RuntimeError" => {
                io.err(&e.text());
                return Ok(1);
            }
            Err(e) => {
                return Err(e.frame(frame_quick_serve(
                    2243,
                    "    names_by_node = {w: _node_container_names(values, ssh_host, w) for w in nodes}\n                        ~~~~~~~~~~~~~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^\n",
                )));
            }
        }
    }
    let names_of = |w: &Option<String>| -> Vec<String> {
        names_by_node
            .iter()
            .find(|(k, _)| k == w)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    let mut parks: Vec<Step> = Vec::new();
    let port = match truthy(&env, "VLLM_PORT") {
        Some(p) => p.to_string(),
        None => lane
            .port
            .filter(|p| *p != 0)
            .map(|p| p.to_string())
            .unwrap_or_default(),
    };
    let base = format!("http://{ssh_host}:{port}/v1");
    let want = get(&env, "SERVED_MODEL_NAME")
        .unwrap_or("")
        .trim_matches(['"', '\''])
        .to_string();
    for w in &nodes {
        let at = w.as_deref().filter(|x| !x.is_empty()).unwrap_or(ssh_host);
        for (idx, name) in current_lanes(&names_of(w).join("\n")) {
            if idx == lane_idx {
                let (ids, _) = probe_models(&base);
                if let Some(ids) = ids.filter(|i| !i.is_empty())
                    && (want.is_empty() || ids_contain(&ids, &want))
                {
                    let model = if want.is_empty() {
                        py_str(&ids[0])
                    } else {
                        want.clone()
                    };
                    io.ok(&format!("lane {lane_idx} is already serving {model} on {base} — refreshing client configs"));
                    configure_serve_clients(
                        io,
                        &base,
                        &model,
                        Some(&values),
                        Some(ssh_host),
                        lane.watch_key,
                    )?;
                    return Ok(0);
                }
                io.warn(&format!("{name} exists but {base} does not answer — removing the stale container and rebooting"));
                parks.push((
                    format!("remove stale {name} on {at}"),
                    node_command(
                        &values,
                        Some(ssh_host),
                        &pycompat::shlex::join(&["docker", "rm", "-f", name.as_str()]),
                        w.as_deref(),
                    ),
                ));
                continue;
            }
            parks.push((
                format!("park {name} on {at}"),
                node_command(
                    &values,
                    Some(ssh_host),
                    &pycompat::shlex::join(&["docker", "rm", "-f", name.as_str()]),
                    w.as_deref(),
                ),
            ));
        }
    }
    let mut external: Vec<&ExternalStack> = Vec::new();
    for stack in &EXTERNAL_STACKS {
        if nodes
            .iter()
            .any(|w| names_of(w).iter().any(|n| n.contains(stack.match_)))
        {
            external.push(stack);
        }
    }
    pyrt::call(&node_command(
        &values,
        Some(ssh_host),
        "mkdir -p ~/.cache/weightless && touch ~/.cache/weightless/lane-switch.lock",
        None,
    ))?;
    for (desc, argv) in &parks {
        io.info(&format!("park: {desc}"));
        if pyrt::call(argv)? != 0 {
            io.err(&format!("parking FAILED: {desc} — switch aborted"));
            return Ok(1);
        }
    }
    for stack in &external {
        io.info(&format!("park: {} (external stack)", stack.name));
        if pyrt::call(&node_command(&values, Some(ssh_host), stack.stop, None))? != 0 {
            io.err(&format!("failed to stop {} — switch aborted", stack.name));
            return Ok(1);
        }
    }
    if !port.is_empty() {
        let r = pyrt::run(&node_command(
            &values,
            Some(ssh_host),
            &format!("ss -tln | grep -q ':{port} ' && echo BUSY || true"),
            None,
        ))?;
        if r.stdout.contains("BUSY") {
            io.err(&format!("port {port} is still bound on {ssh_host} by something this tool does not know — free it and retry"));
            return Ok(1);
        }
    }

    if !skip_assets {
        let token =
            hf_token().map_err(|e| e.frame(frame_quick_serve(2304, "    token = hf_token()\n")))?;
        let cmds = match asset_commands(lane_idx, &values, Some(ssh_host)) {
            Ok(c) => c,
            Err(e) if e.kind() == "ValueError" => {
                io.err(&e.text());
                return Ok(1);
            }
            Err(e) => {
                return Err(e.frame(frame_quick_serve(
                    2306,
                    "    cmds = asset_commands(lane_idx, values, ssh_host)\n",
                )));
            }
        };
        for (desc, argv) in &cmds {
            io.info(&format!("assets: {desc}"));
            let input = if desc.starts_with("download ") {
                Some(format!("{token}\n"))
            } else {
                None
            };
            let rc = pyrt::run_input(argv, input.as_deref())?;
            if rc != 0 {
                io.err(&format!("FAILED ({rc}): {desc} — switch aborted"));
                return Ok(rc);
            }
        }
    } else {
        io.info("assets: skipped (--skip-assets)");
    }

    let cmds: Vec<Step> = deploy_commands(lane_idx, &values, Some(ssh_host))?
        .into_iter()
        .filter(|c| !c.0.starts_with("harden "))
        .collect();
    for (desc, argv) in &cmds {
        io.info(&format!("deploy: {desc}"));
        if pyrt::call(argv)? != 0 {
            io.err(&format!("FAILED: {desc} — fix and re-run"));
            return Ok(1);
        }
    }
    if skip_wait {
        io.ok("boot started");
        return Ok(0);
    }

    io.info(&format!(
        "waiting for {} on {base} ...",
        if want.is_empty() {
            "the endpoint"
        } else {
            want.as_str()
        }
    ));
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        let (ids, _) = probe_models(&base);
        if let Some(ids) = ids.filter(|i| !i.is_empty())
            && (want.is_empty() || ids_contain(&ids, &want))
        {
            let model = if want.is_empty() {
                py_str(&ids[0])
            } else {
                want.clone()
            };
            io.ok(&format!("serving {model} on {base}"));
            configure_serve_clients(
                io,
                &base,
                &model,
                Some(&values),
                Some(ssh_host),
                lane.watch_key,
            )?;
            return Ok(0);
        }
        std::thread::sleep(Duration::from_secs(20));
    }
    io.err("endpoint did not come up within 45 min — diagnose: setup.py (Endpoint)");
    Ok(1)
}

/// `urllib.parse.urlparse(url).hostname`
pub fn urlparse_hostname(url: &str) -> Option<String> {
    let (_, netloc, _) = urlsplit(url);
    let netloc = netloc.rsplit('@').next().unwrap_or("");
    let host = if let Some(rest) = netloc.strip_prefix('[') {
        rest.split(']').next().unwrap_or("").to_string()
    } else {
        netloc.split(':').next().unwrap_or("").to_string()
    };
    if host.is_empty() {
        None
    } else {
        Some(host.to_lowercase())
    }
}

/// `urllib.parse.urlparse(url).port` (None when absent; an invalid port is a ValueError).
pub fn urlparse_port(url: &str) -> PyResult<Option<u16>> {
    let (_, netloc, _) = urlsplit(url);
    let netloc = netloc.rsplit('@').next().unwrap_or("");
    let port = if let Some(rest) = netloc.strip_prefix('[') {
        rest.split_once(']')
            .and_then(|(_, p)| p.strip_prefix(':'))
            .unwrap_or("")
    } else {
        netloc.split_once(':').map(|(_, p)| p).unwrap_or("")
    };
    if port.is_empty() {
        return Ok(None);
    }
    if !port.chars().all(|c| c.is_ascii_digit()) {
        return Err(PyExc::value_error(format!(
            "Port could not be cast to integer value as {}",
            pycompat::str_repr(port)
        )));
    }
    match port.parse::<u32>() {
        Ok(p) if p <= 65535 => Ok(Some(p as u16)),
        _ => Err(PyExc::value_error("Port out of range 0-65535")),
    }
}

/// (scheme, netloc, path) of `urlsplit(url)`.
fn urlsplit(url: &str) -> (String, String, String) {
    let mut rest = url;
    let mut scheme = String::new();
    if let Some(i) = url.find(':') {
        let s = &url[..i];
        if !s.is_empty()
            && s.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        {
            scheme = s.to_lowercase();
            rest = &url[i + 1..];
        }
    }
    let mut netloc = String::new();
    if let Some(r) = rest.strip_prefix("//") {
        let end = r.find(['/', '?', '#']).unwrap_or(r.len());
        netloc = r[..end].to_string();
        rest = &r[end..];
    }
    let end = rest.find(['?', '#']).unwrap_or(rest.len());
    (scheme, netloc, rest[..end].to_string())
}

pub fn diagnose_chain(io: &mut dyn Io, base: Option<&str>) -> PyResult<i32> {
    if g().demo {
        io.info("demo: DNS, TCP and HTTP diagnosis skipped");
        return Ok(0);
    }
    let base = match base.filter(|b| !b.is_empty()) {
        Some(b) => b.to_string(),
        None => io.text("Base URL to diagnose: ", &default_base()?)?,
    };
    let mut base = normalize_base(&base);
    let (scheme, _, _) = urlsplit(&base);
    let mut host = urlparse_hostname(&base).unwrap_or_else(|| base.clone());
    let port = urlparse_port(&base)?.unwrap_or(if scheme == "https" { 443 } else { 80 });
    io.header(&format!("diagnosing {host}:{port}"));
    io.info(&"─".repeat(60));

    match gethostbyname(&host) {
        Ok(ip) => io.ok(&format!("DNS: {host} → {ip}")),
        Err(e) => {
            io.err(&format!("DNS: cannot resolve {host} ({e})"));
            let mut candidates = Vec::new();
            if let Some(h) = urlparse_hostname(&default_base()?) {
                candidates.push(h);
            }
            let saved = read_lane_env()?;
            for key in ["lan-ip", "host"] {
                if let Some(v) = saved.get(key).filter(|v| !v.is_empty()) {
                    candidates.push(v.clone());
                }
            }
            let fallback = candidates
                .into_iter()
                .find(|c| *c != host && !c.ends_with(".local"));
            match fallback {
                Some(f) if host.ends_with(".local") => {
                    io.info(&format!(
                        "mDNS is served by the node itself — retrying last-known IP {f}"
                    ));
                    base = format!("{scheme}://{f}:{port}");
                    host = f;
                }
                _ => {
                    io.info(
                        "fix the name first — /etc/hosts, mDNS (is the node on?), or use an IP",
                    );
                    return Ok(1);
                }
            }
        }
    }

    match create_connection(&host, port) {
        Ok(()) => io.ok(&format!("TCP: {host}:{port} accepts connections")),
        Err(e) => {
            io.err(&format!("TCP: {host}:{port} unreachable ({e})"));
            io.info("the node is up but nothing serves the port — the stack is down");
            remote_diagnose(io, &host)?;
            return Ok(1);
        }
    }

    let (ids, err) = probe_models(&base);
    let Some(ids) = ids else {
        io.err(&format!(
            "HTTP: /v1/models failed ({})",
            err.unwrap_or_default()
        ));
        io.info("something listens but it is not a healthy OpenAI server — check container logs");
        remote_diagnose(io, &host)?;
        return Ok(1);
    };
    io.ok(&format!(
        "HTTP: /v1/models answers — serving: {}",
        ids.iter().map(py_str).collect::<Vec<_>>().join(", ")
    ));
    if ids.is_empty() {
        io.err("No model is ready. A running router alone is not a serving engine.");
        remote_diagnose(io, &host)?;
        return Ok(1);
    }
    let labels: Vec<String> = ids.iter().map(py_str).collect();
    let model = if ids.len() > 1 {
        labels[io.menu("Model to diagnose:", &labels, false, 0)?].clone()
    } else {
        labels[0].clone()
    };
    io.info("Checking generation (up to 180 seconds)...");
    let (content, error) = probe_generation(&base, &model);
    if let Some(e) = error {
        io.err(&format!(
            "Generation failed: {e}. Inspect worker logs even if /health passes."
        ));
        return Ok(1);
    }
    io.ok(&format!(
        "Generation: {}",
        pyrt::cprefix(&content.unwrap_or_default(), 80)
    ));
    Ok(0)
}

/// `socket.gethostbyname(host)`; Err is `str(socket.gaierror)`.
fn gethostbyname(host: &str) -> Result<String, String> {
    use std::net::ToSocketAddrs;
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        return Ok(ip.to_string());
    }
    match (host, 0u16).to_socket_addrs() {
        Ok(addrs) => {
            let v: Vec<_> = addrs.collect();
            match v.iter().find(|a| a.is_ipv4()) {
                Some(a) => Ok(a.ip().to_string()),
                None => Err("[Errno -5] No address associated with hostname".into()),
            }
        }
        Err(e) => Err(gai_text(&e)),
    }
}

fn gai_text(e: &std::io::Error) -> String {
    pycompat::oserr::gai_text(e)
}

/// `socket.create_connection((host, port), timeout=5)`; Err is `str(OSError)`.
fn create_connection(host: &str, port: u16) -> Result<(), String> {
    use std::net::{TcpStream, ToSocketAddrs};
    let addrs: Vec<_> = (host, port)
        .to_socket_addrs()
        .map_err(|e| gai_text(&e))?
        .collect();
    let mut last = None;
    for a in &addrs {
        match TcpStream::connect_timeout(a, Duration::from_secs(5)) {
            Ok(_) => return Ok(()),
            Err(e) => last = Some(e),
        }
    }
    Err(match last {
        Some(e) if e.kind() == std::io::ErrorKind::TimedOut => "timed out".into(),
        Some(e) => {
            let (code, text) = pyrt::errno_text(&e);
            if code != 0 {
                format!("[Errno {code}] {text}")
            } else {
                text
            }
        }
        None => "getaddrinfo returns an empty list".into(),
    })
}

pub fn remote_diagnose(io: &mut dyn Io, host: &str) -> PyResult<Option<i32>> {
    if g().demo {
        io.info("demo: remote diagnosis and boot skipped");
        return Ok(None);
    }
    let saved = read_lane_env()?;
    let loopback = matches!(host, "localhost" | "127.0.0.1" | "::1");
    let omp_host = urlparse_hostname(&default_base()?);
    let ssh_host = if !loopback {
        host.to_string()
    } else {
        omp_host.unwrap_or_else(|| {
            saved
                .get("host")
                .cloned()
                .unwrap_or_else(|| host.to_string())
        })
    };
    let saved_user = saved
        .get("user")
        .cloned()
        .unwrap_or_else(|| pyrt::env_or("USER", ""));
    if !io.confirm(
        "Check the node over ssh (containers, restarts, fabric, GPU)?",
        true,
    )? {
        return Ok(None);
    }
    let ssh_host = pick_host(io, "ssh host", &ssh_host)?;
    let target = format!("{saved_user}@{ssh_host}");
    io.info(&format!("ssh target: {target}"));
    let peers: Vec<String> = ["worker-fabric-ip", "worker2-ip", "worker3-ip"]
        .iter()
        .filter_map(|k| saved.get(*k).filter(|p| !p.is_empty()).cloned())
        .collect();
    let pings: String = peers
        .iter()
        .map(|p| format!("ping -c1 -W2 {p} >/dev/null 2>&1 && echo '{p} UP' || echo '{p} DOWN';"))
        .collect::<Vec<_>>()
        .join(" ");
    let probe = format!(
        "{}{pings}{}",
        concat!(
            "echo '== containers =='; ",
            "docker ps -a --format '{{.Names}} {{.Status}}' ",
            "| grep -i -E 'deepseek|qwen|vllm|inkling|glm|muse|nemotron|switchless' || echo '(no serving container)'; ",
            "echo '== restart-counts =='; ",
            "docker inspect -f '{{.Name}} {{.State.Status}} restarts={{.RestartCount}}' ",
            "$(docker ps -aq) 2>/dev/null ",
            "| grep -i -E 'deepseek|qwen|vllm|inkling|glm|muse|nemotron|switchless' || true; ",
            "echo '== wedge-signature =='; ",
            "for c in $(docker ps -aq --format '{{.Names}}' ",
            "| grep -i -E 'deepseek|qwen|vllm|inkling|glm|muse|nemotron|switchless'); do ",
            "docker logs --tail 300 $c 2>&1 ",
            "| grep -m2 -E 'ring transport failed|runtime poisoned|EngineDeadError|RPC call.*timed out' ",
            "| sed \"s|^|$c: |\"; done; true; ",
            "echo '== fabric =='; ",
            "ip -br addr 2>/dev/null | grep -E '192\\.168\\.100' || echo '(no fabric address on this node)'; ",
            "echo '== peers =='; ",
        ),
        concat!(
            " echo '== gpu =='; ",
            "nvidia-smi --query-gpu=clocks.sm,power.draw,utilization.gpu ",
            "--format=csv,noheader 2>/dev/null || echo '(no GPU?)'"
        )
    );
    io.info(&format!(
        "$ ssh {target} '<containers + restarts + fabric + peers + GPU>'"
    ));
    let mut argv = sv(&["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=6"]);
    argv.extend(ssh_key_args());
    argv.push(target.clone());
    argv.push(probe);
    let r = pyrt::run(&argv)?;
    if r.returncode != 0 {
        io.err(&format!(
            "ssh failed ({}) — node off, or keys/password not set up (set WEIGHTLESS_SSH_KEY to the identity file if it uses a non-default key)",
            r.returncode
        ));
        return Ok(None);
    }
    let out = &r.stdout;
    for line in pyrt::splitlines(out, false) {
        io.info(&format!("  {line}"));
    }
    let crash: Vec<i64> = rx(r"restarts=(\d+)")
        .captures_iter(out)
        .filter_map(|c| c[1].parse::<i64>().ok())
        .collect();
    if let Some(mx) = crash.iter().max().copied().filter(|m| *m > 50) {
        io.err(&format!(
            "crash loop: a serving container restarted {mx} times — vLLM exits fast when its fabric peer is gone and the restart policy re-runs the boot."
        ));
        io.info("the peer gate in lanes/anemll/docker-compose.dsv4.yml holds the boot instead of looping — redeploy the lane to pick it up");
    }
    if out.contains("(no fabric address on this node)") {
        io.err("fabric: this node has NO 192.168.100.x address — the inter-Spark link is down on this side (NO-CARRIER class)");
    }
    if out.contains("ring transport failed") || out.contains("EngineDeadError") {
        io.err("application wedge: GPU work hung and the stack exited cleanly (ring-transport / engine-RPC timeout signature) — the box is healthy, so no self-healing fires. Relaunch the lane through its start script (RoCE GIDs re-resolve there), NOT docker restart");
    }
    let down: Vec<&String> = peers
        .iter()
        .filter(|p| out.contains(&format!("{p} DOWN")))
        .collect();
    if !down.is_empty() {
        io.err(&format!(
            "peer(s) unreachable: {} — the node is off or wedged. Check power + QSFP cable physically; a dead peer cannot be fixed by any restart policy",
            down.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
        ));
    } else if !peers.is_empty() && peers.iter().all(|p| out.contains(&format!("{p} UP"))) {
        io.ok(&format!("fabric peers all reachable: {}", peers.join(", ")));
    }
    if io.confirm("Boot the stack on that node?", false)? {
        let names: Vec<String> = lanes().iter().map(|l| l.name.to_string()).collect();
        let lane_idx = io.menu("Which lane runs there?", &names, false, 0)?;
        let mut values = saved.clone();
        values.insert(
            "user".into(),
            target.split('@').next().unwrap_or("").to_string(),
        );
        if !steer_hook_remote_check(io, lane_idx, &values, &ssh_host)? {
            return Ok(Some(1));
        }
        let (desc, argv) = boot_command(lane_idx, &values, Some(&ssh_host))?;
        io.info(&format!("$ {}", argv.join(" ")));
        if io.confirm(&format!("run: {desc}?"), true)? {
            if !park_other_lanes(io, lane_idx, &values, Some(&ssh_host))? {
                return Ok(Some(1));
            }
            let rc = pyrt::call(&argv)?;
            if rc == 0 {
                io.ok("boot issued — give it a few minutes to load the model");
            } else {
                io.err(&format!("boot FAILED ({rc})"));
            }
        }
    }
    Ok(None)
}

pub fn normalize_base(base: &str) -> String {
    let mut base = pyrt::strip(base).trim_end_matches('/').to_string();
    if !base.contains("://") {
        base = format!("http://{base}");
    }
    if urlsplit(&base).2.is_empty() {
        base.push_str("/v1");
    }
    base
}

pub fn tests_chain(
    io: &mut dyn Io,
    head_host: Option<&str>,
    lane_idx: Option<usize>,
) -> PyResult<i32> {
    let mut preferred_model = String::new();
    let mut head_host = head_host.filter(|h| !h.is_empty()).map(String::from);
    let endpoint = if let Some(idx) = lane_idx {
        let lane = &lanes()[idx];
        let env = env_dict(&pyrt::read_text(&join(&g().here, lane.target))?);
        let hh = head_host
            .clone()
            .or_else(|| truthy(&env, "MASTER_ADDR").map(String::from))
            .unwrap_or_else(|| "localhost".into());
        head_host = Some(hh.clone());
        preferred_model = get(&env, "SERVED_MODEL_NAME")
            .unwrap_or("")
            .trim_matches(['"', '\''])
            .to_string();
        let port = match truthy(&env, "VLLM_PORT") {
            Some(p) => p.to_string(),
            None => req(lane.port, "port")?.to_string(),
        };
        let mut endpoint = format!("http://{}:{port}/v1", url_host(&hh));
        if preferred_model == "inkling-small-nvfp4" {
            let router_base = format!("http://{}:8000/v1", url_host(&hh));
            let (router_ids, _) = probe_models(&router_base);
            if ids_contain(&router_ids.unwrap_or_default(), &preferred_model) {
                endpoint = router_base;
            }
        }
        endpoint
    } else {
        default_base()?
    };
    let mut base =
        normalize_base(&io.text("Base URL of the OpenAI-compatible server: ", &endpoint)?);
    io.info(&format!("probing {base}/models ..."));
    let (mut ids, mut err) = probe_models(&base);
    while ids.is_none() {
        io.err(&format!(
            "probe failed: {}",
            err.clone().unwrap_or_default()
        ));
        let choice = io.menu(
            "endpoint not answering:",
            &[
                "Diagnose the connection (DNS → TCP → HTTP → ssh)".to_string(),
                "Enter a different URL".to_string(),
                "Skip agent setup (endpoint must answer first)".to_string(),
            ],
            false,
            0,
        )?;
        if choice == 0 {
            diagnose_chain(io, Some(&base))?;
            io.info(&format!("re-probing {base}/models ..."));
            (ids, err) = probe_models(&base);
            if ids.is_some() {
                io.ok("endpoint is up now");
            }
        } else if choice == 1 {
            base = normalize_base(&io.text("Base URL: ", &base)?);
            io.info(&format!("probing {base}/models ..."));
            (ids, err) = probe_models(&base);
        } else {
            return Ok(1);
        }
    }
    let ids = ids.unwrap_or_default();
    if ids.is_empty() {
        io.err("endpoint returned no models — agent setup skipped");
        return Ok(1);
    }
    let model = if !preferred_model.is_empty() && !g().demo {
        if !ids_contain(&ids, &preferred_model) {
            io.err(&format!(
                "endpoint is not serving {preferred_model} — agent setup skipped"
            ));
            return Ok(1);
        }
        preferred_model.clone()
    } else {
        let labels: Vec<String> = ids.iter().map(py_str).collect();
        if ids.len() > 1 {
            labels[io.menu("Model to test:", &labels, false, 0)?].clone()
        } else {
            labels[0].clone()
        }
    };
    io.ok(&format!("model: {model}"));
    io.info("Testing a completed answer (first request may need kernel warmup)...");
    let (content, error) = probe_generation(&base, &model);
    if let Some(e) = error {
        io.err(&format!(
            "generation failed: {e} — client defaults were not changed"
        ));
        return Ok(1);
    }
    io.ok(&format!(
        "generation: {}",
        pyrt::cprefix(&content.unwrap_or_default(), 80)
    ));
    let context_length = match served_context(&base, &model).filter(|c| c.v != 0) {
        Some(c) => c,
        None => PyInt::int(model_profile(&model)?.context_length),
    };
    io.info(&format!(
        "Serving context: {} tokens",
        context_length.commas()
    ));
    let head_host = urlparse_hostname(&base)
        .or(head_host)
        .unwrap_or_else(|| "localhost".into());
    let configure_omp = io.confirm("Configure omp (weightless provider)?", true)?;
    let configure_hermes = io.confirm("Configure hermes (~/.hermes/config.yaml)?", true)?;
    if configure_omp {
        let m = install_provider(
            &head_host,
            Some(&model),
            Some(context_length.clone()),
            Some(&base),
        )?;
        io.ok(&m);
        omp_roles_chain(io, &model)?;
    }
    if configure_hermes {
        let m = install_hermes(&head_host, &model, Some(context_length), Some(&base))?;
        io.ok(&m);
        io.info("Hermes configuration updated on this machine. Restart an existing gateway; saved /model session overrides take precedence.");
    }
    if io.confirm("Run the test suite now?", true)? {
        return run_suite(io, &base, &model);
    }
    io.info(&format!(
        "done — later: sh {}",
        join(&join(&join(&g().here, "tests"), "smoke"), "run.sh")
    ));
    Ok(0)
}

pub fn omp_roles_chain(io: &mut dyn Io, model: &str) -> PyResult<()> {
    let reference = format!("{PROVIDER}/{model}");
    let configured = read_omp_model_roles()?;
    let missing: Vec<String> = std::iter::once("default")
        .chain(OMP_EXTRA_ROLES)
        .filter(|r| configured.get(*r) != Some(&reference))
        .map(String::from)
        .collect();
    if missing.is_empty() {
        io.ok(&format!(
            "omp already routes all text roles to '{reference}'"
        ));
    } else if configured.get("default") == Some(&reference) {
        if io.confirm(
            &format!(
                "also route {} (sub-agents, planning, commits) to '{reference}'?",
                missing.join("/")
            ),
            true,
        )? {
            let m = set_omp_model_roles(model, &missing)?;
            io.ok(&m);
        }
    } else {
        let scope = io.menu(
            &format!("Route '{reference}' in omp:"),
            &[
                "default role only — the main session model".to_string(),
                "all text roles — default + smol/slow/plan/task/commit/tiny/advisor/designer (vision untouched)".to_string(),
            ],
            false,
            1,
        )?;
        let roles = if scope == 0 {
            vec!["default".to_string()]
        } else {
            missing
        };
        let m = set_omp_model_roles(model, &roles)?;
        io.ok(&m);
    }
    Ok(())
}

// ---------------------------------------------------------------- entry

pub fn splash_cli(io: &mut CliIO) -> PyResult<()> {
    let tc = logo_truecolor();
    for art in LOGO {
        let mut row = format!("  {art}");
        if io.color {
            row = format!(
                "  {}",
                art.chars()
                    .enumerate()
                    .map(|(j, ch)| if ch != ' ' {
                        format!("{}{ch}{ANSI_RESET}", tc[j])
                    } else {
                        ch.to_string()
                    })
                    .collect::<String>()
            );
        }
        print(&row);
    }
    let state = detect_state()?;
    info_box(io, "local setup", &state, "dim", "head");
    Ok(())
}

pub fn pick_lane(io: &mut dyn Io) -> PyResult<Option<usize>> {
    let mut items: Vec<String> = Vec::new();
    let serving = rx(r" serving$");
    for l in lanes() {
        let name = serving
            .replace(l.name.split(" — ").next().unwrap_or(""), "")
            .into_owned();
        if pyrt::exists(&join(&g().here, l.target)) {
            items.push(format!("{name} — configured"));
        } else {
            items.push(format!("{name} — not configured"));
        }
    }
    items.push("Back".into());
    let sel = io.menu(
        "Serve which lane:  (full chain: env → assets → deploy → clients/tests)",
        &items,
        false,
        0,
    )?;
    if sel == items.len() - 1 {
        return Ok(None);
    }
    Ok(Some(sel))
}

/// `run(io)`: None stands for a chain that returned None.
pub fn run(io: &mut dyn Io) -> PyResult<Option<i32>> {
    let (bun, omp) = prereqs();
    io.info(&format!(
        "bun: {}",
        bun.unwrap_or_else(|| "not found (only needed for omp/tests)".into())
    ));
    io.info(&format!(
        "omp:  {}",
        omp.unwrap_or_else(|| "not found (only needed for tests)".into())
    ));
    io.info("");
    let animate = io.as_tui().is_some();
    loop {
        let choice = io.menu(
            "What to do:",
            &[
                "Serve — a lane on the rig (env → assets → deploy → clients/tests)".to_string(),
                "Watch — live lane metrics (prefill/decode, queue, KV, spec decode)".to_string(),
                "Configure — agent clients (omp / hermes) + endpoint smoke suite".to_string(),
                "Endpoint — layered diagnosis + remote container status".to_string(),
            ],
            animate,
            0,
        )
        .map_err(|e| {
            e.frame(setup_frame(
                2694,
                "run",
                "    choice = io.menu(\"What to do:\", idle=getattr(io, \"animate_logo\", None), items=[\n        \"Serve — a lane on the rig (env → assets → deploy → clients/tests)\",\n    ...<2 lines>...\n        \"Endpoint — layered diagnosis + remote container status\",\n    ])\n",
            ))
        })?;
        if choice == 0 {
            if let Some(idx) = pick_lane(io)? {
                return lane_chain(io, idx);
            }
        } else if choice == 1 {
            return dash_chain(io)
                .map(Some)
                .map_err(|e| e.frame(setup_frame(2705, "run", "    return dash_chain(io)\n")));
        } else if choice == 2 {
            return tests_chain(io, None, None).map(Some);
        } else {
            return diagnose_chain(io, None).map(Some);
        }
    }
}

pub fn dash_chain(io: &mut dyn Io) -> PyResult<i32> {
    let base = io.text("Lane base URL to watch: ", &default_base()?)?;
    let base = normalize_base(&base);
    let base = base.strip_suffix("/v1").unwrap_or(&base).to_string();
    let script = join(&join(&g().here, "scripts"), "dash.py");
    io.info(&format!(
        "starting {script} {base} — Ctrl-C exits; re-run setup.py for the wizard"
    ));
    if let Some(t) = io.as_tui() {
        t.endwin();
    }
    pyrt::discard_out();
    let err = {
        use std::os::unix::process::CommandExt;
        // The Rust binary is the toolkit's front door: its `dash` command is scripts/dash.py.
        let exe = std::env::current_exe()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "weightless".into());
        std::process::Command::new(&exe)
            .arg("dash")
            .arg(&base)
            .exec()
    };
    // os.execvp's own frames, then this function's; `run` adds its call site.
    Err(pyrt::os_error(&err, None)
        .frame("  File \"<frozen os>\", line 627, in _execvpe\n")
        .frame("  File \"<frozen os>\", line 604, in execvp\n")
        .frame(setup_frame(
            2724,
            "dash_chain",
            "    os.execvp(sys.executable, [sys.executable, script, base])\n",
        )))
}

pub fn completion(io: &mut dyn Io, rc: Option<i32>) {
    io.info("");
    if rc == Some(0) {
        info_box(
            io,
            "Setup complete",
            &[
                "Selected setup steps completed.".to_string(),
                "Check the test results above for skips and limitations.".to_string(),
            ],
            "ok",
            "head",
        );
    } else {
        io.warn("setup finished with errors — scroll up for the red rows");
    }
}

/// `sys.exit(rc)` code of a `main()` return value.
pub fn exit_code(rc: Option<i32>) -> i32 {
    rc.unwrap_or(0)
}

pub fn main(argv: &[String]) -> PyResult<Option<i32>> {
    let parsed = crate::cli::parse(argv)?;
    if parsed.command.as_deref() == Some("serve") {
        let mut io = CliIO::new();
        io.header("== weightless serve ==");
        let lane = parsed.lane.join(" ");
        return quick_serve(&mut io, pyrt::strip(&lane), parsed.skip_assets, parsed.skip_wait)
            .map(Some)
            .map_err(|e| {
                e.frame(format!(
                    "  File \"{}\", line 2773, in main\n    return quick_serve(io, \" \".join(args.lane).strip(),\n                       skip_assets=args.skip_assets, skip_wait=args.skip_wait)\n",
                    join(&g().here, "setup.py")
                ))
            });
    }
    if !pyrt::stdin_isatty() {
        return Err(crate::cli::error(
            "setup needs an interactive terminal; use 'serve <lane>' for unattended deployment",
        ));
    }
    if !parsed.plain && pyrt::stdout_isatty() {
        let mut started = false;
        match crate::tui::wrapper(&mut started) {
            Ok(rc) => return Ok(rc),
            Err(crate::tui::TuiFail::Py(e)) => return Err(e),
            Err(crate::tui::TuiFail::Curses(msg)) => {
                if started {
                    pyrt::eprint(&format!("TUI failed: {msg}. Retry with --plain."));
                    return Ok(Some(1));
                }
                pyrt::eprint(&format!("(TUI failed: {msg} — falling back to prompts)"));
            }
        }
    }
    let mut io = CliIO::new();
    io.header("== weightless setup ==");
    io.info("by Matt Suiche (@msuiche)");
    io.info("");
    splash_cli(&mut io)?;
    io.info("");
    let rc = run(&mut io).map_err(|e| e.frame(setup_frame(2796, "main", "    rc = run(io)\n")))?;
    completion(&mut io, rc);
    Ok(rc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yaml_block_spans_indented_body() {
        let text = "a: 1\nproviders:\n  x:\n    k: v\n\n  # c\nother: 2\n";
        let (s, e) = yaml_block(text, "providers", 0).unwrap_or((0, 0));
        assert_eq!(&text[s..e], "providers:\n  x:\n    k: v\n");
        assert!(yaml_block(text, "missing", 0).is_none());
    }

    #[test]
    fn current_lanes_longest_match_wins() {
        let got = current_lanes("qwen38fn-head\nglm53tp2\nglm53\n bad name\nvllm_deepseek_1\n");
        assert_eq!(
            got,
            vec![
                (2, "qwen38fn-head".to_string()),
                (5, "glm53tp2".to_string()),
                (3, "glm53".to_string()),
                (0, "vllm_deepseek_1".to_string())
            ]
        );
    }

    #[test]
    fn url_helpers() {
        assert_eq!(url_host("::1"), "[::1]");
        assert_eq!(url_host(""), "localhost");
        assert_eq!(normalize_base(" node:8000/ "), "http://node:8000/v1");
        assert_eq!(normalize_base("https://h/x/"), "https://h/x");
        assert_eq!(
            urlparse_hostname("http://User@Lane.TEST:8078/v1").as_deref(),
            Some("lane.test")
        );
        assert_eq!(urlparse_hostname("/v1"), None);
    }
}
