//! The rules in Windows' firewall that versions before 0.11 made for direct connections. No program
//! makes one any more; those that are there are removed with the app and the service.
// Only Windows uses this; the tests run on every system.
#![allow(dead_code)]

use crate::paths;

/// Said to who still asks for a rule.
pub const NOT_OPENED: &str = "No firewall rule is needed any more: direct connections were removed in version 0.11.";

/// What the rule is called in Windows' list. The service is another program than the app. The names stay as
/// they were: the uninstaller (windows/remvanta.nsi) and `close` look for exactly them.
pub fn rule_name(service: bool, dev: bool) -> String {
    format!("{}{} direct connection", paths::app_name(dev), if service { " Service" } else { "" })
}

pub fn close_command(name: &str) -> Vec<String> {
    ["advfirewall", "firewall", "delete", "rule", &format!("name={name}")].map(str::to_owned).to_vec()
}

/// Removes a rule. An administrator's program does this. That there is none is fine too.
#[cfg(windows)]
pub fn close(name: &str) {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let program = crate::service::system::system_tool("netsh.exe");
    let _ = std::process::Command::new(program).args(close_command(name)).creation_flags(NO_WINDOW).output();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_and_the_service_and_a_development_build_have_rules_of_their_own() {
        let names = [rule_name(false, false), rule_name(true, false), rule_name(false, true), rule_name(true, true)];
        let different: std::collections::HashSet<_> = names.iter().collect();
        assert_eq!(different.len(), 4);
        assert_eq!(names[0], "Remvanta direct connection", "what the uninstaller looks for");
        assert_eq!(names[1], "Remvanta Service direct connection");
        assert_eq!(close_command(&names[0])[4], format!("name={}", names[0]));
    }
}
