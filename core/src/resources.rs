use std::{env, path::PathBuf};

pub fn resource_path(rel: &str) -> PathBuf {
    let exe_dir = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    let candidate = exe_dir.join(rel);
    if candidate.exists() {
        return candidate;
    }
    // Fallback for dev runs from core/target/{debug,release}: walk up to repo third_party/
    for ancestor in exe_dir.ancestors() {
        let tp = ancestor.join("third_party");
        if tp.is_dir() {
            let direct = tp.join(rel);
            if direct.exists() {
                return direct;
            }
            let softcam = tp.join("softcam").join(rel);
            if softcam.exists() {
                return softcam;
            }
        }
    }
    candidate
}
