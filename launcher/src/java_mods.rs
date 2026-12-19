//! Optional Java-mod compatibility scaffold.
//!
//! OFF by default. When off, nothing scans or loads. This does not run Java mods;
//! it inspects dropped .jar files and produces a compatibility/porting report.

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct JavaModReport {
    pub file: String,
    pub kind: String,
    pub id: Option<String>,
    pub name: Option<String>,
    pub version: Option<String>,
    pub loaders: Vec<String>,
    pub dependencies: Vec<String>,
    pub mixins: Vec<String>,
    pub has_code: bool,
    pub has_assets: bool,
    pub has_data: bool,
    pub status: String,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ScanReport {
    pub enabled: bool,
    pub inbox: String,
    pub mods: Vec<JavaModReport>,
    pub summary: String,
}

pub fn enabled_path() -> PathBuf {
    crate::backend::data_dir().join("java-mod-compat.enabled")
}

pub fn is_enabled() -> bool {
    fs::read_to_string(enabled_path()).ok().map(|s| s.trim() == "1" || s.trim().eq_ignore_ascii_case("true")).unwrap_or(false)
}

pub fn set_enabled(on: bool) {
    let path = enabled_path();
    if let Some(parent) = path.parent() { let _ = fs::create_dir_all(parent); }
    let _ = fs::write(path, if on { "1" } else { "0" });
}

pub fn inbox_dir() -> PathBuf {
    crate::backend::data_dir().join("java-mods").join("inbox")
}

pub fn report_path() -> PathBuf {
    crate::backend::data_dir().join("java-mods").join("report.json")
}

pub fn ensure_dirs() {
    let _ = fs::create_dir_all(inbox_dir());
    let rp = report_path();
    if !rp.exists() {
        let report = ScanReport { enabled: is_enabled(), inbox: inbox_dir().display().to_string(), mods: Vec::new(), summary: "No scan yet.".into() };
        let _ = fs::write(&rp, serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()));
    }
}

pub fn scan() -> ScanReport {
    let inbox = inbox_dir();
    if !is_enabled() {
        return ScanReport { enabled: false, inbox: inbox.display().to_string(), mods: Vec::new(), summary: "Disabled. Turn on Java mod compatibility to scan.".into() };
    }
    ensure_dirs();
    let mut mods = Vec::new();
    let mut entries: Vec<PathBuf> = fs::read_dir(&inbox)
        .ok()
        .into_iter()
        .flat_map(|r| r.flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("jar")).unwrap_or(false))
        .collect();
    entries.sort();
    for path in entries {
        mods.push(scan_jar(&path));
    }
    let runnable = mods.iter().filter(|m| m.status == "assets-only").count();
    let partial = mods.iter().filter(|m| m.status == "manual-port").count();
    let summary = if mods.is_empty() {
        "No .jar files found in inbox.".to_string()
    } else {
        format!("{} mod(s) scanned: {} assets/data-only, {} need manual port. No Java mods are executed.", mods.len(), runnable, partial)
    };
    let report = ScanReport { enabled: is_enabled(), inbox: inbox.display().to_string(), mods, summary };
    let _ = fs::write(report_path(), serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()));
    report
}

fn scan_jar(path: &Path) -> JavaModReport {
    let file = path.file_name().and_then(|s| s.to_str()).unwrap_or("mod.jar").to_string();
    let mut report = JavaModReport {
        file,
        kind: "unknown-java-mod".into(),
        id: None, name: None, version: None,
        loaders: Vec::new(), dependencies: Vec::new(), mixins: Vec::new(),
        has_code: false, has_assets: false, has_data: false,
        status: "manual-port".into(),
        notes: Vec::new(),
    };
    let Ok(f) = fs::File::open(path) else {
        report.notes.push("Could not read jar file.".into());
        return report;
    };
    let Ok(mut zip) = zip::ZipArchive::new(f) else {
        report.notes.push("Not a valid jar/zip.".into());
        return report;
    };

    for i in 0..zip.len() {
        let Ok(entry) = zip.by_index(i) else { continue; };
        let name = entry.enclosed_name()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| entry.name().map(|n| n.to_string()).unwrap_or_default());
        if name.ends_with(".class") { report.has_code = true; }
        if name.starts_with("assets/") { report.has_assets = true; }
        if name.starts_with("data/") { report.has_data = true; }
    }

    // Fabric / Quilt
    if let Some(text) = read_zip_entry(&mut zip, "fabric.mod.json") {
        report.kind = "fabric".into();
        report.loaders.push("fabric".into());
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            report.id = v.get("id").and_then(|x| x.as_str()).map(|s| s.to_string());
            report.name = v.get("name").and_then(|x| x.as_str()).map(|s| s.to_string()).or_else(|| report.id.clone());
            report.version = v.get("version").and_then(|x| x.as_str()).map(|s| s.to_string());
            if let Some(deps) = v.get("depends").and_then(|x| x.as_object()) {
                report.dependencies = deps.keys().cloned().collect();
            }
            collect_mixins(&v, &mut report.mixins);
        }
        report.notes.push("Fabric mod metadata found.".into());
    }
    if let Some(text) = read_zip_entry(&mut zip, "quilt.mod.json") {
        report.kind = "quilt".into();
        report.loaders.push("quilt".into());
        if report.name.is_none() { report.name = Some("Quilt mod".into()); }
        report.notes.push("Quilt mod metadata found.".into());
        // best-effort mixin extraction
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            collect_mixins(&v, &mut report.mixins);
        }
    }
    // Forge / NeoForge
    if let Some(text) = read_zip_entry(&mut zip, "META-INF/mods.toml").or_else(|| read_zip_entry(&mut zip, "META-INF/neoforge.mods.toml")) {
        if report.kind == "unknown-java-mod" { report.kind = "forge-like".into(); }
        report.loaders.push("forge/neoforge".into());
        parse_toml_basic(&text, &mut report);
        report.notes.push("Forge/NeoForge mods.toml found.".into());
    }

    // mixin configs
    for i in 0..zip.len() {
        let Ok(entry) = zip.by_index(i) else { continue; };
        let name = entry.enclosed_name()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| entry.name().map(|n| n.to_string()).unwrap_or_default());
        let lower = name.to_lowercase();
        if lower.ends_with(".mixins.json") || (lower.contains("mixin") && lower.ends_with(".json")) {
            if !report.mixins.contains(&name) { report.mixins.push(name); }
        }
    }

    if !report.mixins.is_empty() {
        report.notes.push("Contains mixins: needs manual port / no automatic runtime support.".into());
    }
    if report.has_code {
        report.notes.push("Contains Java bytecode (.class): cannot run in Rust without a Java compat runtime.".into());
    }
    if report.has_assets || report.has_data {
        report.notes.push("Contains assets/data that may be reusable.".into());
    }

    report.status = if report.has_code {
        "manual-port".into()
    } else if report.has_assets || report.has_data {
        "assets-only".into()
    } else {
        "unknown".into()
    };

    report
}

fn read_zip_entry(zip: &mut zip::ZipArchive<fs::File>, name: &str) -> Option<String> {
    use std::io::Read;
    let mut entry = zip.by_name(name).ok()?;
    let mut out = String::new();
    entry.read_to_string(&mut out).ok()?;
    Some(out)
}

fn collect_mixins(v: &serde_json::Value, out: &mut Vec<String>) {
    match v.get("mixins") {
        Some(serde_json::Value::Array(arr)) => {
            for item in arr {
                if let Some(s) = item.as_str() { out.push(s.to_string()); }
                else if let Some(cfg) = item.get("config").and_then(|x| x.as_str()) { out.push(cfg.to_string()); }
            }
        }
        Some(serde_json::Value::String(s)) => out.push(s.clone()),
        _ => {}
    }
    if let Some(obj) = v.get("quilt_loader").and_then(|q| q.get("mixin")).and_then(|m| m.as_array()) {
        for item in obj { if let Some(s)=item.as_str(){ out.push(s.to_string()); } }
    }
}

fn parse_toml_basic(text: &str, report: &mut JavaModReport) {
    // minimal best-effort parsing without adding toml dep
    for line in text.lines() {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("modId").and_then(|r| r.trim().strip_prefix('=')).map(str::trim) {
            if report.id.is_none() { report.id = Some(v.trim_matches('"').to_string()); }
        }
        if let Some(v) = line.strip_prefix("displayName").and_then(|r| r.trim().strip_prefix('=')).map(str::trim) {
            if report.name.is_none() { report.name = Some(v.trim_matches('"').to_string()); }
        }
        if let Some(v) = line.strip_prefix("version").and_then(|r| r.trim().strip_prefix('=')).map(str::trim) {
            let val = v.trim_matches('"').to_string();
            if report.version.is_none() && val != "${file.jarVersion}" { report.version = Some(val); }
        }
    }
    if report.name.is_none() { report.name = report.id.clone(); }
}
