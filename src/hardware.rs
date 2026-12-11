//! What this computer can run: memory, graphics cards, and whether a model of a given size fits.
//!
//! A model needs room for its weights (about its download size), for the conversation it is
//! holding (the "KV cache", which grows with the context size) and a little working space. It
//! runs fastest entirely on a graphics card's own memory, slower split between the card and main
//! memory, and slowest on the processor alone. Models Ollama already has loaded count as free
//! room, since Ollama unloads them to make way.
//!
//! Linux reads /proc/meminfo, `nvidia-smi` for NVIDIA cards and sysfs for AMD cards. Elsewhere
//! only the total memory is known, and the verdict says so.

use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};

/// Working space beyond weights and conversation: compute buffers, the runner itself.
const OVERHEAD: u64 = 700_000_000;
/// How much of the free room a model may take before it counts as a squeeze.
const HEADROOM: f64 = 0.92;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Gpu {
    pub name: String,
    pub vram_total: u64,
    pub vram_free: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Hardware {
    pub ram_total: u64,
    /// Free right now (what the system says is available), not counting loaded models.
    pub ram_available: Option<u64>,
    pub gpus: Vec<Gpu>,
}

impl Hardware {
    pub fn vram_total(&self) -> u64 {
        self.gpus.iter().map(|g| g.vram_total).sum()
    }
    pub fn vram_free(&self) -> u64 {
        self.gpus.iter().map(|g| g.vram_free).sum()
    }
}

/// This computer's hardware, read at most every few seconds.
pub fn detect() -> Hardware {
    static CACHE: std::sync::Mutex<Option<(Instant, Hardware)>> = std::sync::Mutex::new(None);
    let mut c = CACHE.lock().unwrap();
    if let Some((at, h)) = c.as_ref() {
        if at.elapsed() < Duration::from_secs(5) {
            return h.clone();
        }
    }
    let h = read();
    *c = Some((Instant::now(), h.clone()));
    h
}

fn read() -> Hardware {
    let total = crate::runtime::memory_gb().map(|g| g << 30).unwrap_or(0);
    let mut h = Hardware {
        ram_total: total,
        ..Default::default()
    };
    if cfg!(target_os = "linux") {
        if let Ok(info) = std::fs::read_to_string("/proc/meminfo") {
            let kb = |key: &str| {
                info.lines()
                    .find(|l| l.starts_with(key))
                    .and_then(|l| l.split_whitespace().nth(1))
                    .and_then(|v| v.parse::<u64>().ok())
                    .map(|k| k * 1024)
            };
            if let Some(t) = kb("MemTotal:") {
                h.ram_total = t;
            }
            h.ram_available = kb("MemAvailable:");
        }
        h.gpus = nvidia().into_iter().chain(amd()).collect();
    }
    h
}

fn nvidia() -> Vec<Gpu> {
    let Ok(out) = std::process::Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,memory.total,memory.used",
            "--format=csv,noheader,nounits",
        ])
        .stderr(std::process::Stdio::null())
        .output()
    else {
        return vec![];
    };
    parse_nvidia(&String::from_utf8_lossy(&out.stdout))
}

fn parse_nvidia(text: &str) -> Vec<Gpu> {
    text.lines()
        .filter_map(|l| {
            let mut p = l.split(',').map(str::trim);
            let name = p.next()?.to_string();
            let total: u64 = p.next()?.parse().ok()?;
            let used: u64 = p.next()?.parse().ok()?;
            Some(Gpu {
                name,
                vram_total: total << 20,
                vram_free: total.saturating_sub(used) << 20,
            })
        })
        .filter(|g| g.vram_total > 0)
        .collect()
}

/// AMD cards report their memory in sysfs. Integrated graphics with a small carve-out of main
/// memory (under 2 GB) don't count as a card of their own.
fn amd() -> Vec<Gpu> {
    let Ok(rd) = std::fs::read_dir("/sys/class/drm") else {
        return vec![];
    };
    let mut out = vec![];
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let dev = e.path().join("device");
        let num = |f: &str| {
            std::fs::read_to_string(dev.join(f))
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
        };
        let (Some(total), Some(used)) = (num("mem_info_vram_total"), num("mem_info_vram_used"))
        else {
            continue;
        };
        if total < 2 << 30 {
            continue;
        }
        let label = std::fs::read_to_string(dev.join("product_name"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "AMD graphics".into());
        out.push(Gpu {
            name: label,
            vram_total: total,
            vram_free: total.saturating_sub(used),
        });
    }
    out
}

/// What Ollama has loaded right now: (name, bytes in memory, bytes of that on a graphics card).
pub fn loaded_models() -> Vec<(String, u64, u64)> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(3)))
        .build()
        .into();
    let Ok(mut r) = agent
        .get(&format!("{}/api/ps", crate::agent::ollama_root()))
        .call()
    else {
        return vec![];
    };
    let v: Value = r.body_mut().read_json().unwrap_or(Value::Null);
    v["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            Some((
                m["name"].as_str().or(m["model"].as_str())?.to_string(),
                m["size"].as_u64().unwrap_or(0),
                m["size_vram"].as_u64().unwrap_or(0),
            ))
        })
        .collect()
}

/// Room for a model, counting what loaded models hold (Ollama makes way for a new one).
#[derive(Clone, Copy, Debug, Default)]
pub struct Room {
    pub ram_total: u64,
    pub ram_free: Option<u64>,
    pub vram_total: u64,
    pub vram_free: u64,
}

pub fn room(h: &Hardware, loaded: &[(String, u64, u64)]) -> Room {
    let in_vram: u64 = loaded.iter().map(|l| l.2).sum();
    let in_ram: u64 = loaded.iter().map(|l| l.1.saturating_sub(l.2)).sum();
    Room {
        ram_total: h.ram_total,
        ram_free: h
            .ram_available
            .map(|a| (a + in_ram).min(h.ram_total.max(a))),
        vram_total: h.vram_total(),
        vram_free: (h.vram_free() + in_vram).min(h.vram_total()),
    }
}

/// Bytes the conversation takes at `ctx` tokens, from what Ollama reports about the model
/// (layers, key/value heads and their size). `None` when it doesn't say.
pub fn kv_bytes(info: &Value, ctx: u64) -> Option<u64> {
    let mi = info["model_info"].as_object()?;
    let get = |suffix: &str| {
        mi.iter()
            .find(|(k, _)| k.ends_with(suffix))
            .map(|(_, v)| v.clone())
    };
    let num = |v: Option<Value>| -> Option<f64> {
        match v? {
            Value::Number(n) => n.as_f64(),
            // Some models give one value per layer: their average is what adds up.
            Value::Array(a) if !a.is_empty() => {
                let xs: Vec<f64> = a.iter().filter_map(Value::as_f64).collect();
                (!xs.is_empty()).then(|| xs.iter().sum::<f64>() / xs.len() as f64)
            }
            _ => None,
        }
    };
    let layers = num(get(".block_count"))?;
    let heads = num(get(".attention.head_count"));
    let kv_heads = num(get(".attention.head_count_kv")).or(heads)?;
    let embed = num(get(".embedding_length"));
    let head_dim = |key: &str| {
        num(get(key)).or_else(|| match (embed, heads) {
            (Some(e), Some(h)) if h > 0.0 => Some(e / h),
            _ => None,
        })
    };
    let k = head_dim(".attention.key_length")?;
    let v = head_dim(".attention.value_length").unwrap_or(k);
    // Two bytes per value (16-bit), keys and values, every layer.
    let bytes = ctx as f64 * layers * kv_heads * (k + v) * 2.0;
    (bytes.is_finite() && bytes > 0.0).then_some(bytes as u64)
}

/// Bytes needed to run a model with weights of `weights` bytes, and `kv` for its conversation
/// when known (else a typical share for a model of that size).
pub fn need(weights: u64, kv: Option<u64>) -> u64 {
    let kv = kv.unwrap_or_else(|| (weights / 8).clamp(300_000_000, 4_000_000_000));
    weights + kv + OVERHEAD
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Fit {
    /// gpu | split | ram | tight | no | unknown
    pub verdict: &'static str,
    /// A few words for a badge.
    pub label: String,
    /// A sentence for a tooltip.
    pub detail: String,
    pub need_bytes: u64,
}

fn gb(b: u64) -> String {
    let g = b as f64 / 1e9;
    if g < 10.0 {
        format!("{g:.1} GB")
    } else {
        format!("{g:.0} GB")
    }
}

/// Rough speed on the processor alone, from how much memory each word has to read.
fn cpu_speed(weights: u64) -> &'static str {
    match weights {
        0..=2_500_000_000 => "quick replies on the processor",
        2_500_000_001..=6_000_000_000 => "a few words a second on the processor",
        6_000_000_001..=12_000_000_000 => "slow on the processor: about a word or two a second",
        _ => "very slow on the processor: well under a word a second",
    }
}

/// Whether a model needing `need` bytes (with `weights` of it being the model itself) fits.
pub fn fit(r: &Room, need: u64, weights: u64) -> Fit {
    let f = |verdict, label: &str, detail: String| Fit {
        verdict,
        label: label.into(),
        detail,
        need_bytes: need,
    };
    if r.ram_total == 0 {
        return f(
            "unknown",
            "",
            format!("Needs about {} of memory.", gb(need)),
        );
    }
    let total = r.ram_total + r.vram_total;
    let ram_free = r.ram_free.unwrap_or(r.ram_total);
    let room = |b: u64| (b as f64 * HEADROOM) as u64;
    if r.vram_total > 0 && need <= room(r.vram_free) {
        return f(
            "gpu",
            "Fits on graphics card",
            format!(
                "Needs about {} and fits in your graphics card's {} free: fast.",
                gb(need),
                gb(r.vram_free)
            ),
        );
    }
    if r.vram_total > 0 && need <= room(r.vram_free + ram_free) {
        return f(
            "split",
            "Fits (card + memory)",
            format!(
                "Needs about {}: part runs on your graphics card ({} free), the rest in main memory. Works, at a medium speed.",
                gb(need),
                gb(r.vram_free)
            ),
        );
    }
    if need <= room(ram_free) {
        return f(
            "ram",
            "Fits in memory",
            format!(
                "Needs about {} of the {} free{}: {}.",
                gb(need),
                gb(ram_free),
                if r.vram_total > 0 {
                    ""
                } else {
                    " (no graphics card found, so it runs on the processor)"
                },
                cpu_speed(weights)
            ),
        );
    }
    if need <= room(total) {
        return f(
            "tight",
            "Tight: close other apps",
            format!(
                "Needs about {}, and {} is free right now (of {} in all). Close other apps first, or it may fail or crawl.",
                gb(need),
                gb(ram_free + r.vram_free),
                gb(total)
            ),
        );
    }
    f(
        "no",
        "Too big for this computer",
        format!(
            "Needs about {}, more than this computer's {}{}. It will fail with a compute error or barely move; pick a smaller size.",
            gb(need),
            gb(r.ram_total),
            if r.vram_total > 0 {
                format!(" of memory plus {} on the graphics card", gb(r.vram_total))
            } else {
                " of memory".into()
            }
        ),
    )
}

/// Everything about the hardware the app shows, and the room for models right now.
pub fn summary() -> (Hardware, Room, Vec<(String, u64, u64)>) {
    let h = detect();
    let loaded = loaded_models();
    let r = room(&h, &loaded);
    (h, r, loaded)
}

pub fn summary_json(h: &Hardware, loaded: &[(String, u64, u64)]) -> Value {
    json!({
        "ram_total": h.ram_total,
        "ram_available": h.ram_available,
        "gpus": h.gpus,
        "loaded": loaded.iter().map(|(n, s, v)| json!({"name": n, "size": s, "size_vram": v})).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;

    #[test]
    fn verdicts_follow_where_the_model_fits() {
        let laptop = Room {
            ram_total: 16 * GB,
            ram_free: Some(10 * GB),
            vram_total: 0,
            vram_free: 0,
        };
        assert_eq!(fit(&laptop, need(2 * GB, None), 2 * GB).verdict, "ram");
        assert_eq!(fit(&laptop, need(11 * GB, None), 11 * GB).verdict, "tight");
        let no = fit(&laptop, need(20 * GB, None), 20 * GB);
        assert_eq!(no.verdict, "no");
        assert!(no.detail.contains("16 GB"), "{}", no.detail);
        let gamer = Room {
            ram_total: 32 * GB,
            ram_free: Some(20 * GB),
            vram_total: 12 * GB,
            vram_free: 11 * GB,
        };
        assert_eq!(fit(&gamer, need(5 * GB, None), 5 * GB).verdict, "gpu");
        assert_eq!(fit(&gamer, need(18 * GB, None), 18 * GB).verdict, "split");
        assert_eq!(fit(&Room::default(), GB, GB).verdict, "unknown");
    }

    #[test]
    fn loaded_models_count_as_room() {
        let h = Hardware {
            ram_total: 16 * GB,
            ram_available: Some(4 * GB),
            gpus: vec![Gpu {
                name: "card".into(),
                vram_total: 8 * GB,
                vram_free: 2 * GB,
            }],
        };
        let r = room(&h, &[("big".into(), 9 * GB, 6 * GB)]);
        assert_eq!(r.ram_free, Some(7 * GB));
        assert_eq!(r.vram_free, 8 * GB);
    }

    #[test]
    fn conversation_memory_comes_from_the_model_shape() {
        // A Llama-3-8B-like model: 32 layers, 8 KV heads of 128 dims: 128 KiB per token.
        let info = json!({"model_info": {
            "llama.block_count": 32, "llama.attention.head_count": 32,
            "llama.attention.head_count_kv": 8, "llama.embedding_length": 4096}});
        assert_eq!(kv_bytes(&info, 8192), Some(8192 * 32 * 8 * 256 * 2));
        let per_layer = json!({"model_info": {
            "x.block_count": 2, "x.attention.head_count_kv": [4, 8],
            "x.attention.key_length": 64, "x.attention.value_length": 64}});
        assert_eq!(kv_bytes(&per_layer, 10), Some(10 * 2 * 6 * 128 * 2));
        assert_eq!(kv_bytes(&Value::Null, 10), None);
        assert!(need(GB, None) > GB + OVERHEAD);
    }

    #[test]
    fn nvidia_smi_output_is_read() {
        let g = parse_nvidia("NVIDIA GeForce RTX 3060, 12288, 1024\nbad line\n");
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].vram_total, 12288 << 20);
        assert_eq!(g[0].vram_free, 11264 << 20);
    }
}
