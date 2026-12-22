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
pub fn open_commands(exe: &Path, name: &str) -> Vec<Vec<String>> {
    let program = format!("program={}", exe.display());
    let rule = |words: &[&str]| ["advfirewall", "firewall"].iter().chain(words).map(|word| (*word).to_owned()).collect::<Vec<_>>();
    vec![
        // Cancel in Windows' own question leaves rules that block, and those win over ours.
        rule(&["delete", "rule", "name=all", "dir=in", &program]),
        rule(&[
            "add",
            "rule",
            &format!("name={name}"),
            "dir=in",
            "action=allow",
            "profile=any",
            &program,
            &format!("remoteip={OWN_NETWORK}"),
        ]),
    ]
}

pub fn close_command(name: &str) -> Vec<String> {
    ["advfirewall", "firewall", "delete", "rule", &format!("name={name}")].map(str::to_owned).to_vec()
}

/// Whether what Windows says about the rule is about this program. The words around the
/// path are in the language of the system, the path is not.
pub fn is_open(shown: &str, exe: &Path) -> bool {
    shown.to_lowercase().contains(&exe.display().to_string().to_lowercase())
}

/// The command that opens the port where one of the usual Linux firewalls is on.
pub fn linux_hint(ufw: Option<&str>, firewalld: bool, port: u16) -> Option<String> {
    if ufw.is_some_and(|conf| conf.lines().any(|line| line.trim().eq_ignore_ascii_case("ENABLED=yes"))) {
        Some(format!("sudo ufw allow {port}/tcp"))
    } else if firewalld {
        Some(format!("sudo firewall-cmd --permanent --add-port={port}/tcp && sudo firewall-cmd --reload"))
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
pub fn firewall_state(port: u16) -> Firewall {
    #[cfg(windows)]
    {
        let _ = port;
        let exe = std::env::current_exe().unwrap_or_default();
        let shown = netsh(&["advfirewall", "firewall", "show", "rule", &format!("name={}", rule_name(false, paths::DEV)), "verbose"]);
        Firewall { blocked: !is_open(&shown.unwrap_or_default(), &exe), hint: String::new() }
    }
    #[cfg(target_os = "linux")]
    {
        let ufw = std::fs::read_to_string("/etc/ufw/ufw.conf").ok();
        Firewall { blocked: false, hint: linux_hint(ufw.as_deref(), Path::new("/run/firewalld").exists(), port).unwrap_or_default() }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = port;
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
    for (at, command) in open_commands(exe, name).iter().enumerate() {
        let done = netsh(&command.iter().map(String::as_str).collect::<Vec<_>>());
        // The first only clears the way, and fails when there was nothing.
        if at > 0 {
            done?;
        }
    }
    Ok("Other computers on this network can reach this PC.".into())
}

#[cfg(windows)]
fn netsh(arguments: &[&str]) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let program = crate::service::system::system_tool("netsh.exe");
    let output =
        std::process::Command::new(program).args(arguments).creation_flags(NO_WINDOW).output().map_err(|e| format!("netsh: {e}"))?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if output.status.success() { Ok(text) } else { Err(format!("netsh: {text}")) }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn the_rule_is_for_this_program_and_the_own_network_only() {
        let exe = Path::new(r"C:\Users\Ann Lee\AppData\Local\Programs\Remvanta\Remvanta.exe");
        let commands = open_commands(exe, "Remvanta direct connection");
        // What Windows wrote when its own question was answered with Cancel goes first: a rule
        // that blocks is stronger than one that allows.
        assert_eq!(commands[0], ["advfirewall", "firewall", "delete", "rule", "name=all", "dir=in", &format!("program={}", exe.display())]);
        let rule = commands.last().unwrap();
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
    fn the_rule_must_be_for_this_very_program() {
        let text = "Rule Name:   Remvanta direct connection\r\nProgram:   C:\\Program Files\\Remvanta\\Remvanta.exe\r\n";
        assert!(is_open(text, Path::new(r"c:\program files\remvanta\REMVANTA.exe")));
        assert!(!is_open(text, Path::new(r"C:\Users\Ann\Remvanta.exe")));
        assert!(!is_open("", Path::new(r"C:\Users\Ann\Remvanta.exe")));
    }

    #[test]
    fn a_linux_firewall_that_is_on_gets_its_command() {
        assert_eq!(linux_hint(None, false, 47820), None);
        assert_eq!(linux_hint(Some("# on or off\nENABLED=no\n"), false, 47820), None);
        assert_eq!(linux_hint(Some("ENABLED=yes\n"), false, 5000).as_deref(), Some("sudo ufw allow 5000/tcp"));
        assert_eq!(
            linux_hint(None, true, 47820).as_deref(),
            Some("sudo firewall-cmd --permanent --add-port=47820/tcp && sudo firewall-cmd --reload")
        );
    }
}
