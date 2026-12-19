use assistant_engine::hardware::{parse_gpu_csv, place_experts, place_pair, select_device};
use serde_json::{Value, json};
use std::env::consts::{ARCH, OS};
use std::process::Command;
use sysinfo::{CpuRefreshKind, System};

pub fn system() -> Value {
    let Ok(mut system) = System::new() else {
        return json!({"systemWarning": "Sonde CPU et RAM indisponible"});
    };
    system.refresh_memory();
    system.refresh_cpu_list(CpuRefreshKind::nothing());
    // Keep the platform and architecture identifiers of the existing CLI.
    let os = match OS {
        "windows" => "win32",
        "macos" => "darwin",
        other => other,
    };
    let arch = match ARCH {
        "x86_64" => "x64",
        "x86" => "ia32",
        "aarch64" => "arm64",
        other => other,
    };
    json!({
        "os": os, "architecture": arch, "threads": system.cpus().len(),
        "cpu": system.cpus().first().map(|cpu| cpu.brand()),
        "totalRamMib": system.total_memory() / (1 << 20),
        "freeRamMib": system.free_memory() / (1 << 20),
    })
}

pub enum Layout {
    Single,
    Experts(u64, std::path::PathBuf),
    Pair(u64, Vec<(usize, u64)>),
}

pub fn gpu(
    margin: u64,
    required: Option<u64>,
    preferred: Option<u32>,
    layout: Layout,
) -> Result<Value, String> {
    let output = Command::new("nvidia-smi")
        .args([
            "--query-gpu=index,uuid,name,memory.total,memory.used,memory.free",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .map_err(|_| "nvidia-smi indisponible")?;
    if !output.status.success() {
        return Err("Échec du relevé NVIDIA".into());
    }
    let gpus = parse_gpu_csv(&String::from_utf8_lossy(&output.stdout), margin)?;
    if let Layout::Pair(secondary, placements) = layout {
        if preferred.is_some() {
            return Err("Deux GPU requis. Retire ASSISTANT_GPU pour ce profil.".into());
        }
        let pair = required.and_then(|mib| place_pair(&gpus, mib, secondary, &placements));
        return Ok(json!({"gpus":gpus, "recommendedIndex":pair.map(|p|p.0),
            "secondaryIndex":pair.map(|p|p.1), "cpuLayers":pair.map(|p|p.2)}));
    }
    if let (Some(mib), Layout::Experts(context, file)) = (required, layout) {
        let layout =
            crate::gguf::inspect(&file, context).map_err(|e| format!("Lecture GGUF : {e}"))?;
        let plan = place_experts(&gpus, mib, preferred, layout.fixed, &layout.layers);
        return Ok(
            json!({"gpus":gpus, "recommendedIndex":plan.as_ref().map(|p|p.index),
            "cpuLayers":plan.as_ref().map(|p|p.cpu_layers), "estimatedMib":plan.map(|p|p.estimated_mib),
            "fingerprint":layout.fingerprint, "pleMib":layout.ple.div_ceil(1<<20)}),
        );
    }
    let recommendation = required.and_then(|mib| select_device(&gpus, mib, preferred));
    Ok(json!({"gpus": gpus, "recommendedIndex": recommendation}))
}
