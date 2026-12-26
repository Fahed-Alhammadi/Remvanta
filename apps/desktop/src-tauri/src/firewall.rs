//! The computer's firewall and direct connections. Windows lets nobody reach a program until
//! an administrator allows it; most Linux desktops have no firewall on, and where there is
//! one the page shows the command that opens the port.
// Each system uses its own part of this; the tests run on all of them.
#![allow(dead_code)]

use std::path::Path;

use serde::Serialize;

use crate::paths;

const OWN_NETWORK: &str = "LocalSubnet,10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,100.64.0.0/10,fc00::/7,fe80::/10";

/// What the rule is called in Windows' list. The service is another program than the app.
pub fn rule_name(service: bool, dev: bool) -> String {
    format!("{}{} direct connection", paths::app_name(dev), if service { " Service" } else { "" })
}

/// What an administrator runs (with netsh.exe) to let the own network reach this program.
/// It is for the program and not for one port, so another port needs no other rule.
pub fn open_command(exe: &Path, name: &str) -> Vec<String> {
    ["advfirewall", "firewall", "add", "rule", &format!("name={name}"), "dir=in", "action=allow", "profile=any"]
        .into_iter()
        .map(str::to_owned)
        .chain([format!("program={}", exe.display()), format!("remoteip={OWN_NETWORK}")])
        .collect()
}

/// How Windows' own list of rules stands to a program. Each rule is a name and a text such as
/// `v2.32|Action=Block|Active=TRUE|Dir=In|App=C:\\...\\Remvanta.exe|Name=remvanta|`, the same in every language.
#[derive(Debug, Default, PartialEq)]
pub struct Rules {
    /// The rule this app made is there.
    pub ours: bool,
    /// The rules that keep others out. Cancel in Windows' own question leaves them, and they
    /// win over any rule that allows.
    pub blocks: Vec<String>,
}

pub fn rules(all: impl IntoIterator<Item = (String, String)>, exe: &Path, name: &str) -> Rules {
    let exe = exe.display().to_string().to_lowercase();
    let mut found = Rules::default();
    for (id, text) in all {
        let part = |key: &str| text.split('|').find_map(|part| part.strip_prefix(key)?.strip_prefix('=')).unwrap_or_default();
        if part("App").to_lowercase() != exe || part("Dir") != "In" || part("Active") != "TRUE" {
            continue;
        }
        match part("Action") {
            "Block" => found.blocks.push(id),
            "Allow" if part("Name") == name => found.ours = true,
            _ => {}
        }
    }
    found
}

/// Removes exactly these rules, and no other of the person's.
pub fn remove_command(ids: &[String]) -> String {
    ids.iter().map(|id| format!("Remove-NetFirewallRule -Name '{}'", id.replace('\'', "''"))).collect::<Vec<_>>().join("; ")
}

pub fn close_command(name: &str) -> Vec<String> {
    ["advfirewall", "firewall", "delete", "rule", &format!("name={name}")].map(str::to_owned).to_vec()
}

/// The command that opens the port where one of the usual Linux firewalls is on.
pub fn linux_hint(ufw: Option<&str>, firewalld: bool, port: u16) -> Option<String> {
    if ufw.is_some_and(|conf| conf.lines().any(|line| line.trim().eq_ignore_ascii_case("ENABLED=yes"))) {
        Some(format!("sudo ufw allow {port}/tcp"))
    } else if firewalld {
        Some(format!(
            "sudo firewall-cmd --permanent --add-port={port}/tcp && sudo firewall-cmd --permanent --add-service=mdns && sudo firewall-cmd --reload"
        ))
    } else {
        None
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Firewall {
    /// Windows has no rule that lets others reach this program.
    blocked: bool,
    /// Linux: the command that opens the port, when a firewall is on.
    hint: String,
}

/// How the firewall stands to direct connections on this port.
#[tauri::command(async)]
pub fn firewall_state(port: u16, service: bool) -> Firewall {
    #[cfg(windows)]
    {
        let _ = port;
        let exe = if service { crate::service::system::installed_exe() } else { std::env::current_exe().unwrap_or_default() };
        let stands = rules(listed(), &exe, &rule_name(service, paths::DEV));
        Firewall { blocked: !stands.ours || !stands.blocks.is_empty(), hint: String::new() }
    }
    #[cfg(target_os = "linux")]
    {
        let _ = service;
        let ufw = std::fs::read_to_string("/etc/ufw/ufw.conf").ok();
        Firewall { blocked: false, hint: linux_hint(ufw.as_deref(), Path::new("/run/firewalld").exists(), port).unwrap_or_default() }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (port, service);
        Firewall::default()
    }
}

/// Asks an administrator (Windows' own question) to let other computers reach this program.
#[tauri::command]
pub fn firewall_open() -> Result<(), String> {
    #[cfg(windows)]
    {
        let own = std::env::current_exe().map_err(|e| e.to_string())?;
        crate::service::system::as_administrator(&own, "direct-firewall open")
    }
    #[cfg(not(windows))]
    Ok(())
}

/// The administrator's side of it, for the program that runs.
#[cfg(windows)]
pub fn set(open: bool, exe: &Path, name: &str) -> Result<String, String> {
    if !open {
        // Nothing to remove is fine too.
        let _ = netsh(&close_command(name).iter().map(String::as_str).collect::<Vec<_>>());
        return Ok("The firewall rule is removed.".into());
    }
    let before = rules(listed(), exe, name);
    if !before.blocks.is_empty() {
        run("WindowsPowerShell\\v1.0\\powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", &remove_command(&before.blocks)])?;
    }
    if !before.ours {
        netsh(&open_command(exe, name).iter().map(String::as_str).collect::<Vec<_>>())?;
    }
    Ok("Other computers on this network can reach this PC.".into())
}

/// Windows' list of rules. Anyone may read it.
#[cfg(windows)]
fn listed() -> Vec<(String, String)> {
    const LIST: &str = r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules";
    let Ok(key) = windows_registry::LOCAL_MACHINE.open(LIST) else { return Vec::new() };
    let Ok(values) = key.values() else { return Vec::new() };
    values.filter_map(|(name, value)| Some((name, String::try_from(value).ok()?))).collect()
}

#[cfg(windows)]
fn netsh(arguments: &[&str]) -> Result<String, String> {
    run("netsh.exe", arguments)
}

#[cfg(windows)]
fn run(tool: &str, arguments: &[&str]) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let program = crate::service::system::system_tool(tool);
    let output =
        std::process::Command::new(program).args(arguments).creation_flags(NO_WINDOW).output().map_err(|e| format!("{tool}: {e}"))?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if output.status.success() { Ok(text) } else { Err(format!("{tool}: {text}")) }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn the_rule_is_for_this_program_and_the_own_network_only() {
        let exe = Path::new(r"C:\Users\Ann Lee\AppData\Local\Programs\Remvanta\Remvanta.exe");
        let rule = open_command(exe, "Remvanta direct connection");
        for part in
            ["add", "name=Remvanta direct connection", "dir=in", "action=allow", "profile=any", &format!("program={}", exe.display())]
        {
            assert!(rule.iter().any(|word| word == part), "{part}");
        }
        let from = rule.iter().find(|word| word.starts_with("remoteip=")).unwrap();
        assert_eq!(from, "remoteip=LocalSubnet,10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,100.64.0.0/10,fc00::/7,fe80::/10");
    }

    #[test]
    fn the_app_and_the_service_and_a_development_build_have_rules_of_their_own() {
        let names = [rule_name(false, false), rule_name(true, false), rule_name(false, true), rule_name(true, true)];
        let different: std::collections::HashSet<_> = names.iter().collect();
        assert_eq!(different.len(), 4);
        assert_eq!(close_command(&names[0])[4], format!("name={}", names[0]));
    }

    #[test]
    fn a_rule_that_blocks_is_found_and_only_that_one_is_removed() {
        let exe = Path::new(r"C:\Users\Ann\Remvanta.exe");
        let rule = |id: &str, action: &str, active: &str, dir: &str, app: &str, name: &str| {
            (id.to_owned(), format!("v2.32|Action={action}|Active={active}|Dir={dir}|Protocol=6|App={app}|Name={name}|"))
        };
        let ours = "Remvanta direct connection";
        let all = vec![
            rule("{1}", "Allow", "TRUE", "In", r"c:\users\ann\REMVANTA.exe", ours),
            rule(r"TCP Query User{2}C:\users\ann\remvanta.exe", "Block", "TRUE", "In", r"C:\users\ann\remvanta.exe", "remvanta.exe"),
            rule("{3}", "Block", "TRUE", "In", r"C:\other\remvanta.exe", "remvanta.exe"),
            rule("{4}", "Block", "FALSE", "In", r"C:\users\ann\remvanta.exe", "remvanta.exe"),
            rule("{5}", "Block", "TRUE", "Out", r"C:\users\ann\remvanta.exe", "remvanta.exe"),
            rule("{6}", "Allow", "TRUE", "In", r"C:\users\ann\remvanta.exe", "the person's own"),
        ];
        let found = rules(all, exe, ours);
        assert!(found.ours);
        assert_eq!(found.blocks, [r"TCP Query User{2}C:\users\ann\remvanta.exe"]);
        assert_eq!(rules(Vec::new(), exe, ours), Rules::default());
        assert_eq!(
            remove_command(&["{1}".into(), "it's".into()]),
            "Remove-NetFirewallRule -Name '{1}'; Remove-NetFirewallRule -Name 'it''s'"
        );
    }

    #[test]
    fn a_linux_firewall_that_is_on_gets_its_command() {
        assert_eq!(linux_hint(None, false, 47820), None);
        assert_eq!(linux_hint(Some("# on or off\nENABLED=no\n"), false, 47820), None);
        assert_eq!(linux_hint(Some("ENABLED=yes\n"), false, 5000).as_deref(), Some("sudo ufw allow 5000/tcp"));
        assert_eq!(
            linux_hint(None, true, 47820).as_deref(),
            Some(
                "sudo firewall-cmd --permanent --add-port=47820/tcp && sudo firewall-cmd --permanent --add-service=mdns && sudo firewall-cmd --reload"
            )
        );
    }
}
