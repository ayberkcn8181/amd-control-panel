//! Prints everything the core layer can detect as JSON.
//! Run with `cargo run -p amdcp-core --example probe`.

use std::thread::sleep;
use std::time::Duration;

use amdcp_core::{cpu, gpu};
use serde_json::json;

fn main() {
    let mut sampler = cpu::CpuSampler::new();
    sleep(Duration::from_millis(500));
    let cpu_metrics = sampler.sample();

    let gpus: Vec<_> = gpu::Gpu::discover()
        .iter()
        .map(|g| {
            json!({
                "info": g.info(),
                "capabilities": g.capabilities(),
                "metrics": g.metrics(),
                "performance_level": g.performance_level().ok(),
                "power_profiles": g.power_profiles().ok(),
                "power_cap": g.power_cap(),
                "od_table": g.od_table().ok(),
                "sclk_levels": g.dpm_levels(gpu::ClockDomain::Sclk).ok(),
            })
        })
        .collect();

    let out = json!({
        "cpu": {
            "info": cpu::info(),
            "capabilities": cpu::capabilities(),
            "settings": cpu::settings(),
            "metrics": cpu_metrics,
        },
        "gpus": gpus,
    });
    println!("{}", serde_json::to_string_pretty(&out).unwrap());
}
