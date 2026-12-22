use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

const BUNDLE_ID: &str = "com.alexmylonas.glasscal";

/// Returns whether GlassCal is currently configured to launch at login.
pub fn is_enabled() -> bool {
    if is_bundled_app() {
        sm_app_service_enabled()
    } else {
        launch_agent_path().is_some_and(|p| p.exists())
    }
}

/// Enables or disables Launch at Login and returns the resulting actual state.
pub fn set_enabled(enable: bool) -> bool {
    if is_bundled_app() {
        sm_app_service_set_enabled(enable);
        sm_app_service_enabled()
    } else {
        set_launch_agent_enabled(enable);
        launch_agent_path().is_some_and(|p| p.exists())
    }
}

pub fn is_bundled_app() -> bool {
    std::env::current_exe()
        .ok()
        .is_some_and(|exe| is_app_bundle_path(&exe))
}

fn is_app_bundle_path(exe: &Path) -> bool {
    let Some(macos_dir) = exe.parent() else {
        return false;
    };
    let Some(contents_dir) = macos_dir.parent() else {
        return false;
    };
    let Some(app_dir) = contents_dir.parent() else {
        return false;
    };
    macos_dir.file_name() == Some(OsStr::new("MacOS"))
        && contents_dir.file_name() == Some(OsStr::new("Contents"))
        && app_dir.extension() == Some(OsStr::new("app"))
}

// --- Native macOS 13+ SMAppService.mainAppService (for GlassCal.app bundles) ---

#[cfg(target_os = "macos")]
#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C" {}

#[cfg(target_os = "macos")]
const SM_APP_SERVICE_STATUS_ENABLED: isize = 1;
#[cfg(target_os = "macos")]
const SM_APP_SERVICE_STATUS_REQUIRES_APPROVAL: isize = 2;

#[cfg(target_os = "macos")]
fn sm_app_service_status() -> Option<isize> {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};

    let cls = AnyClass::get(c"SMAppService")?;
    unsafe {
        let service: *mut AnyObject = msg_send![cls, mainAppService];
        if service.is_null() {
            return None;
        }
        let status: isize = msg_send![service, status];
        Some(status)
    }
}

#[cfg(target_os = "macos")]
fn sm_app_service_enabled() -> bool {
    sm_app_service_status() == Some(SM_APP_SERVICE_STATUS_ENABLED)
}

#[cfg(target_os = "macos")]
fn sm_app_service_set_enabled(enable: bool) {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject, Bool};

    let Some(cls) = AnyClass::get(c"SMAppService") else {
        return;
    };

    unsafe {
        let service: *mut AnyObject = msg_send![cls, mainAppService];
        if service.is_null() {
            return;
        }

        let mut error: *mut AnyObject = std::ptr::null_mut();
        if enable {
            let ok: Bool = msg_send![service, registerAndReturnError: &mut error];
            if !ok.as_bool() {
                let status: isize = msg_send![service, status];
                if status == SM_APP_SERVICE_STATUS_REQUIRES_APPROVAL {
                    let _: () = msg_send![cls, openSystemSettingsLoginItems];
                }
            }
        } else {
            let _: Bool = msg_send![service, unregisterAndReturnError: &mut error];
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn sm_app_service_enabled() -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
fn sm_app_service_set_enabled(_enable: bool) {}

// --- LaunchAgent plist fallback (for unbundled CLI binaries like `cargo install glasscal`) ---

fn launch_agent_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(
        PathBuf::from(home)
            .join("Library/LaunchAgents")
            .join(format!("{BUNDLE_ID}.plist")),
    )
}

fn set_launch_agent_enabled(enable: bool) {
    let Some(plist_path) = launch_agent_path() else {
        return;
    };

    if enable {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        if let Some(parent) = plist_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let plist = format_launch_agent_plist(&exe);
        let _ = fs::write(&plist_path, plist);
    } else {
        let _ = fs::remove_file(&plist_path);
    }
}

fn format_launch_agent_plist(exe: &Path) -> String {
    let escaped = xml_escape(&exe.to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{BUNDLE_ID}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{escaped}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
"#
    )
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_app_bundle_paths() {
        assert!(is_app_bundle_path(Path::new(
            "/Applications/GlassCal.app/Contents/MacOS/glasscal"
        )));
        assert!(!is_app_bundle_path(Path::new(
            "/Users/alex/.cargo/bin/glasscal"
        )));
        assert!(!is_app_bundle_path(Path::new(
            "/Users/alex/target/release/glasscal"
        )));
    }

    #[test]
    fn escapes_launch_agent_plist_xml() {
        let plist = format_launch_agent_plist(Path::new("/Users/a&b/bin/glasscal"));
        assert!(plist.contains("<string>com.alexmylonas.glasscal</string>"));
        assert!(plist.contains("<string>/Users/a&amp;b/bin/glasscal</string>"));
        assert!(plist.contains("<key>RunAtLoad</key>"));
    }
}
