use std::collections::HashSet;

use agent_core::{PolicyDecision, PolicyDenial, ToolPolicy};
use agent_tools::{CLICK_SCREEN_TOOL_NAME, DRAG_SCREEN_TOOL_NAME};
use platform_ports::{KeyCode, KeyCombo};
use serde_json::Value;

use crate::tools::PRESS_HOTKEY_TOOL_NAME;

#[derive(Debug, Clone, Default)]
pub struct DesktopToolPolicy;

impl DesktopToolPolicy {
    pub fn new() -> Self {
        Self
    }
}

fn collect_hold_keys(args: &Value, keys: &mut HashSet<KeyCode>) {
    let Some(items) = args.get("hold_keys").and_then(Value::as_array) else {
        return;
    };
    for item in items {
        if let Some(raw) = item.as_str()
            && let Some(code) = KeyCode::parse(raw)
        {
            keys.insert(code);
        }
    }
}

fn is_ctrl_alt_delete(keys: &HashSet<KeyCode>) -> bool {
    keys.contains(&KeyCode::Ctrl) && keys.contains(&KeyCode::Alt) && keys.contains(&KeyCode::Delete)
}

impl ToolPolicy for DesktopToolPolicy {
    fn evaluate(&self, tool_name: &str, args: &Value) -> PolicyDecision {
        match tool_name {
            PRESS_HOTKEY_TOOL_NAME => {
                let mut combined = HashSet::new();
                collect_hold_keys(args, &mut combined);
                let keys_raw = args
                    .get("keys")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim();
                if let Ok(combo) = KeyCombo::parse(keys_raw) {
                    combined.extend(combo.modifiers);
                    combined.insert(combo.key);
                }
                if is_ctrl_alt_delete(&combined) {
                    PolicyDecision::Deny(PolicyDenial::new(
                        "system_disruption",
                        format!("Blocked disruptive hotkey combination in '{PRESS_HOTKEY_TOOL_NAME}'."),
                    ))
                } else {
                    PolicyDecision::Allow
                }
            }
            CLICK_SCREEN_TOOL_NAME | DRAG_SCREEN_TOOL_NAME => {
                let mut held = HashSet::new();
                collect_hold_keys(args, &mut held);
                if is_ctrl_alt_delete(&held) {
                    PolicyDecision::Deny(PolicyDenial::new(
                        "system_disruption",
                        format!("Blocked disruptive hold_keys combination in '{tool_name}'."),
                    ))
                } else {
                    PolicyDecision::Allow
                }
            }
            _ => PolicyDecision::Allow,
        }
    }
}

#[cfg(test)]
mod tests {
    use agent_tools::SYSTEM_CONTROL_TOOL_NAME;
    use serde_json::json;

    use super::*;

    #[test]
    fn hotkey_and_fallthrough_tools() {
        let p = DesktopToolPolicy::new();

        for denied_hotkey in [
            " Ctrl + Alt + Delete ",
            "Alt+Ctrl+Delete",
            "Ctrl+Alt+Del",
            "Control+Alt+Delete",
            "Control + Alt + Del",
            "LCtrl+LAlt+Del",
            "RCtrl+RAlt+Delete",
            "Ctrl+Shift+Alt+Delete",
        ] {
            let hotkey_deny = p.evaluate(PRESS_HOTKEY_TOOL_NAME, &json!({ "keys": denied_hotkey }));
            assert!(
                matches!(hotkey_deny, PolicyDecision::Deny(ref d) if d.code == "system_disruption"),
                "expected Deny for {denied_hotkey:?}, got {hotkey_deny:?}"
            );
        }

        for denied_call in [
            (
                PRESS_HOTKEY_TOOL_NAME,
                json!({ "hold_keys": ["Ctrl", "Alt"], "keys": "Delete" }),
            ),
            (
                PRESS_HOTKEY_TOOL_NAME,
                json!({ "hold_keys": ["Ctrl"], "keys": "Alt+Del" }),
            ),
            (
                PRESS_HOTKEY_TOOL_NAME,
                json!({ "hold_keys": ["rctrl", "ralt"], "keys": "del" }),
            ),
            (
                CLICK_SCREEN_TOOL_NAME,
                json!({ "target": "x", "hold_keys": ["Ctrl", "Alt", "Delete"] }),
            ),
            (
                DRAG_SCREEN_TOOL_NAME,
                json!({ "from_target": "a", "to_target": "b", "hold_keys": ["RCtrl", "RAlt", "Del"] }),
            ),
        ] {
            let decision = p.evaluate(denied_call.0, &denied_call.1);
            assert!(
                matches!(decision, PolicyDecision::Deny(ref d) if d.code == "system_disruption"),
                "expected Deny for {} {:?}, got {decision:?}",
                denied_call.0,
                denied_call.1
            );
        }

        for allowed_hotkey in [
            "Alt+F4",
            "Shift+Delete",
            "Ctrl+C",
            "",
            "Ctrl++Delete",
            "UnknownKey",
        ] {
            assert_eq!(
                p.evaluate(PRESS_HOTKEY_TOOL_NAME, &json!({ "keys": allowed_hotkey })),
                PolicyDecision::Allow,
                "expected Allow for {allowed_hotkey:?}"
            );
        }
        assert_eq!(
            p.evaluate(
                PRESS_HOTKEY_TOOL_NAME,
                &json!({ "hold_keys": ["Alt"], "keys": "Tab", "repeat": 3 })
            ),
            PolicyDecision::Allow
        );
        assert_eq!(
            p.evaluate(
                CLICK_SCREEN_TOOL_NAME,
                &json!({ "target": "item", "hold_keys": ["Shift"] })
            ),
            PolicyDecision::Allow
        );

        // UI click & drag fall through to Allow regardless of target/context text
        for label in [
            "Factory Reset",
            "Reset PC",
            "Format Drive",
            "Delete Account",
            "Xóa tài khoản",
            "Pay Now",
            "Confirm Payment",
            "Thanh toán",
            "Chuyển khoản",
        ] {
            assert_eq!(
                p.evaluate(CLICK_SCREEN_TOOL_NAME, &json!({ "target": label })),
                PolicyDecision::Allow,
                "expected Allow for {label}"
            );
        }
        assert_eq!(
            p.evaluate(
                DRAG_SCREEN_TOOL_NAME,
                &json!({ "from_target": "item", "to_context": "Confirm Payment" })
            ),
            PolicyDecision::Allow
        );

        // Other tools fall through to Allow
        assert_eq!(
            p.evaluate(
                SYSTEM_CONTROL_TOOL_NAME,
                &json!({ "action": "set_brightness", "value": 50 })
            ),
            PolicyDecision::Allow
        );
    }
}
