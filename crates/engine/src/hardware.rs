use serde::Serialize;

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gpu {
    pub index: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
    pub name: String,
    pub total_mib: u64,
    pub used_mib: u64,
    pub free_mib: u64,
    pub available_mib: u64,
}

pub fn parse_gpu_csv(csv: &str, margin_mib: u64) -> Result<Vec<Gpu>, String> {
    let mut gpus = Vec::new();
    for line in csv.lines().filter(|s| !s.trim().is_empty()) {
        let (index, rest) = line.split_once(',').ok_or("Ligne nvidia-smi invalide")?;
        let (uuid, rest) = match rest.split_once(',') {
            Some((uuid, rest)) if uuid.trim().starts_with("GPU-") => {
                (Some(uuid.trim().to_owned()), rest)
            }
            _ => (None, rest),
        };
        let mut fields = rest.rsplitn(4, ',').map(str::trim);
        let mut memory = || {
            fields
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .ok_or("VRAM non renseignée")
        };
        let free_mib = memory()?;
        let used_mib = memory()?;
        let total_mib = memory()?;
        let name = fields
            .next()
            .ok_or("Nom de GPU manquant")?
            .trim_matches('"');
        if free_mib > total_mib || used_mib > total_mib || name.is_empty() {
            return Err("Mesures GPU incohérentes".into());
        }
        gpus.push(Gpu {
            index: index.trim().parse().map_err(|_| "Index GPU invalide")?,
            uuid,
            name: name.into(),
            total_mib,
            used_mib,
            free_mib,
            available_mib: free_mib.saturating_sub(margin_mib),
        });
    }
    Ok(gpus)
}

// No implicit sharding. Only an explicit pair request may use two devices.
pub fn best_fit(gpus: &[Gpu], required_mib: u64) -> Option<u32> {
    select_device(gpus, required_mib, None)
}

pub fn select_device(gpus: &[Gpu], required_mib: u64, preferred: Option<u32>) -> Option<u32> {
    gpus.iter()
        .filter(|g| preferred.is_none_or(|i| g.index == i))
        .filter(|g| g.available_mib >= required_mib)
        .min_by_key(|g| g.available_mib)
        .map(|g| g.index)
}

/// Ordered budgets include the runtime on each device. A pinned single GPU
/// cannot authorize the use of a second card.
pub fn select_pair(gpus: &[Gpu], primary: u64, secondary: u64) -> Option<(u32, u32)> {
    let eligible = |g: &&Gpu| g.uuid.is_some();
    gpus.iter()
        .filter(eligible)
        .filter(|a| a.available_mib >= primary)
        .filter_map(|a| {
            let b = gpus
                .iter()
                .filter(eligible)
                .filter(|b| b.index != a.index && b.uuid != a.uuid && b.available_mib >= secondary)
                .max_by_key(|b| b.available_mib)?;
            Some((a, b))
        })
        .max_by_key(|(a, b)| (a.available_mib, b.available_mib))
        .map(|(a, b)| (a.index, b.index))
}

/// Each CPU prefix saves a cumulative number of MiB on the primary GPU only.
/// Keep both devices' margins and prefer the smallest prefix that fits.
pub fn place_pair(
    gpus: &[Gpu],
    primary: u64,
    secondary: u64,
    placements: &[(usize, u64)],
) -> Option<(u32, u32, usize)> {
    placements
        .iter()
        .filter_map(|&(layers, savings)| {
            let required = primary.checked_sub(savings)?;
            if required == 0 {
                return None;
            }
            let (a, b) = select_pair(gpus, required, secondary)?;
            Some((a, b, layers))
        })
        .min_by_key(|&(_, _, layers)| layers)
}

/// The backend keeps a prefix on the CPU. Its suffix, the shared weights
/// and the runtime reserve must all fit on the same device.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    pub index: u32,
    pub cpu_layers: usize,
    pub estimated_mib: u64,
}

pub fn place_experts(
    gpus: &[Gpu],
    minimum_mib: u64,
    preferred: Option<u32>,
    fixed_bytes: u64,
    layers: &[u64],
) -> Option<Placement> {
    if layers.is_empty() || layers.contains(&0) {
        return None;
    }
    let mut bytes = fixed_bytes;
    let mut best = None;
    for cpu_layers in (0..=layers.len()).rev() {
        let estimated_mib = minimum_mib.max(bytes.div_ceil(1 << 20));
        let Some(gpu) = gpus
            .iter()
            .filter(|g| g.uuid.is_some() && preferred.is_none_or(|i| g.index == i))
            .filter(|g| g.available_mib >= estimated_mib)
            .min_by_key(|g| (g.available_mib, g.index))
        else {
            break;
        };
        best = Some(Placement {
            index: gpu.index,
            cpu_layers,
            estimated_mib,
        });
        if cpu_layers > 0 {
            bytes = bytes.checked_add(layers[cpu_layers - 1])?;
        }
    }
    best
}

/// Each candidate must finish the same two fixed-length generations.
/// Compare elapsed time for the pair, including neither load nor prompt time.
pub fn fastest_draft(samples: &[[f64; 2]; 5]) -> Option<usize> {
    if samples
        .iter()
        .flatten()
        .any(|ms| !ms.is_finite() || *ms <= 0.0 || *ms > 900_000.0)
    {
        return None;
    }
    samples
        .iter()
        .map(|s| s[0] + s[1])
        .enumerate()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}
