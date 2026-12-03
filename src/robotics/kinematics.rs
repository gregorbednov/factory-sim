use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;

use crate::model_io::ModelDocument;
use crate::sim::backend::Commands;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Chain {
    pub base: String,
    pub tip: String,
}

#[derive(Serialize, Deserialize)]
pub struct Solution {
    pub solver: String,
    pub base: String,
    pub tip: String,
    pub positions: Commands,
    pub transform: [[f64; 4]; 4],
    pub position_error_m: Option<f64>,
}

pub fn solve(
    doc: &ModelDocument,
    chain: &Chain,
    positions: &Commands,
    target: Option<[f64; 3]>,
    tolerance_m: f64,
) -> Result<Solution> {
    ensure!(
        tolerance_m.is_finite() && tolerance_m > 0.0,
        "expected positive Cartesian tolerance"
    );
    ensure!(
        target.iter().flatten().all(|v| v.is_finite()),
        "invalid Cartesian target"
    );
    let request = serde_json::json!({"urdf":doc.urdf().context("kinematics requires an imported URDF or expanded Xacro")?,
         "base":chain.base, "tip":chain.tip, "positions":positions,"target":target,"tolerance_m":tolerance_m});
    let temp = tempfile::tempdir()?;
    let input = temp.path().join("request.json");
    std::fs::File::create(&input)?.write_all(&serde_json::to_vec(&request)?)?;
    let python = std::env::var_os("FACTORY_KINEMATICS_PYTHON")
        .map(PathBuf::from)
        .unwrap_or_else(|| "python3".into());
    let out = Command::new(python)
        .args(["-c", include_str!("../../adapters/robotics/kinematics.py")])
        .arg(input)
        .output()
        .context("start IKPy solver")?;
    ensure!(
        out.status.success(),
        "IKPy: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(serde_json::from_slice(&out.stdout)?)
}
