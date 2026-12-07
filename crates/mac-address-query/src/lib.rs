//! NyaTerm 第三方插件：离线 MAC 地址厂商查询。
//!
//! 终端右键菜单会把宿主上下文（JSON，含 `selection`）放进 `ActionInput.text`。
//! 插件从中提取 MAC，也接受显式 `mac` 参数；整个查询过程不访问网络或文件。

mod oui;

use std::collections::BTreeSet;

use nyaterm_plugin_api::protocol::{HostRequest, PanelElement};
use nyaterm_plugin_api::{ActionInput, ActionResult, ErrorKind, Plugin, PluginError, Value};

const ACTION_LOOKUP: &str = "lookup";
const PANEL_ID: &str = "mac-address-query";
const UNKNOWN_VENDOR: &str = "未收录";
const FORMAT_HINT: &str =
    "支持带分隔符的 MAC 格式，例如 AA:BB:CC:DD:EE:FF、AA-BB-CC-DD-EE-FF 或 aabb.ccdd.eeff";

#[derive(Default)]
struct MacAddressQuery;

impl Plugin for MacAddressQuery {
    fn invoke(&mut self, input: ActionInput) -> Result<ActionResult, PluginError> {
        if input.action != ACTION_LOOKUP {
            return Err(invalid(format!(
                "不支持的操作：{}，请使用 {ACTION_LOOKUP}",
                input.action
            )));
        }

        let (source, from_argument) = match input.arguments.iter().find(|arg| arg.name == "mac") {
            Some(argument) => match &argument.value {
                Value::Text(text) if !text.trim().is_empty() => (text.clone(), true),
                Value::Text(_) => (
                    selection_text(input.text.as_deref().unwrap_or_default()),
                    false,
                ),
                _ => return Err(invalid("参数 mac 必须是字符串")),
            },
            None => (
                selection_text(input.text.as_deref().unwrap_or_default()),
                false,
            ),
        };

        if source.trim().is_empty() {
            return Err(invalid(format!(
                "请先在终端中选中包含 MAC 地址的文本，或填写 mac 参数（{FORMAT_HINT}）"
            )));
        }

        let addresses = parse_macs(&source);
        if addresses.is_empty() {
            let message = if from_argument {
                format!(
                    "无法从输入中解析 MAC 地址：{}。{FORMAT_HINT}。",
                    preview(&source)
                )
            } else {
                format!("选中内容中未找到 MAC 地址。{FORMAT_HINT}。")
            };
            return Err(invalid(message));
        }

        let request = panel_request(&addresses);
        show_panel(&request).map_err(|message| PluginError {
            kind: ErrorKind::Failed,
            message: format!("无法显示结果面板：{message}。请确认插件已启用并声明 ui 能力。"),
        })?;
        // 空文本结果让宿主只保留工具面板，不额外显示文本预览。
        Ok(ActionResult::Text(String::new()))
    }

    fn task_ready(&mut self, task: u64) {
        // 面板请求也占用任务槽；及时 poll 掉完成事件，避免累计到上限。
        drain_task(task);
    }
}

fn invalid(message: impl Into<String>) -> PluginError {
    PluginError {
        kind: ErrorKind::InvalidInput,
        message: message.into(),
    }
}

/// 宿主终端菜单传入的是 `{"session": ..., "selection": "..."}`。
/// 其他来源（例如直接调用）按纯文本处理。
fn selection_text(text: &str) -> String {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .and_then(|value| {
            value
                .get("selection")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| text.to_owned())
}

fn preview(text: &str) -> String {
    let text = text.trim();
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(80).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MacAddress {
    /// 12 位（完整 MAC）大写十六进制数字。
    digits: String,
}

impl MacAddress {
    fn display(&self) -> String {
        let mut output = String::with_capacity(self.digits.len() + self.digits.len() / 2);
        for (index, pair) in self.digits.as_bytes().chunks(2).enumerate() {
            if index > 0 {
                output.push(':');
            }
            output.push_str(std::str::from_utf8(pair).expect("ASCII hexadecimal"));
        }
        output
    }
}

fn panel_request(addresses: &[MacAddress]) -> HostRequest {
    HostRequest::ShowPanel {
        session: None,
        id: PANEL_ID.into(),
        title: "MAC 地址查询".into(),
        elements: vec![table_element(addresses)],
    }
}

fn table_element(addresses: &[MacAddress]) -> PanelElement {
    PanelElement::Table {
        columns: vec!["MAC 地址".into(), "厂商".into()],
        rows: addresses
            .iter()
            .map(|address| {
                let vendor = oui::lookup_mac(&address.digits).unwrap_or(UNKNOWN_VENDOR);
                vec![address.display(), vendor.to_owned()]
            })
            .collect(),
    }
}

#[cfg(target_arch = "wasm32")]
fn show_panel(request: &HostRequest) -> Result<(), String> {
    nyaterm_plugin_api::host::submit(request).map(|_| ())
}

#[cfg(not(target_arch = "wasm32"))]
fn show_panel(_request: &HostRequest) -> Result<(), String> {
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn drain_task(task: u64) {
    let _ = nyaterm_plugin_api::host::poll(task);
}

#[cfg(not(target_arch = "wasm32"))]
fn drain_task(_task: u64) {}

enum Parsed {
    Found(MacAddress, usize),
    /// 消耗了一段 MAC 形状的文本，但不合法；跳过它，避免从中间截取出前缀。
    Invalid(usize),
    None,
}

fn parse_macs(text: &str) -> Vec<MacAddress> {
    let bytes = text.as_bytes();
    let mut addresses = Vec::new();
    let mut seen = BTreeSet::new();
    let mut index = 0;

    while index < bytes.len() {
        if !bytes[index].is_ascii_hexdigit() {
            index += 1;
            continue;
        }
        if index > 0 && bytes[index - 1].is_ascii_hexdigit() {
            index += 1;
            continue;
        }

        match parse_at(bytes, index) {
            Parsed::Found(address, end)
                if end == bytes.len()
                    || (!bytes[end].is_ascii_hexdigit() && !is_separator(bytes[end])) =>
            {
                if seen.insert(address.digits.clone()) {
                    addresses.push(address);
                }
                index = end;
            }
            Parsed::Found(_, end) => {
                index = end.max(index + 1);
            }
            Parsed::Invalid(end) => {
                index = end.max(index + 1);
            }
            Parsed::None => {
                index += 1;
            }
        }
    }

    addresses
}

fn parse_at(bytes: &[u8], start: usize) -> Parsed {
    let mut end = start;
    while end < bytes.len() && bytes[end].is_ascii_hexdigit() {
        end += 1;
    }
    let leading_group = end - start;

    if end < bytes.len() && is_separator(bytes[end]) {
        if leading_group != 2 && leading_group != 4 {
            return Parsed::Invalid(end);
        }
        let separator = bytes[end];
        let (digits, groups, consumed, trailing) =
            parse_groups(bytes, start, leading_group, separator);
        let valid_groups = match leading_group {
            2 => groups == 6,
            4 => groups == 3,
            _ => false,
        };
        if !trailing && valid_groups {
            Parsed::Found(MacAddress { digits }, consumed)
        } else {
            Parsed::Invalid(consumed.max(end))
        }
    } else {
        match leading_group {
            length if length > 12 => Parsed::Invalid(end),
            _ => Parsed::None,
        }
    }
}

fn parse_groups(
    bytes: &[u8],
    start: usize,
    group_len: usize,
    separator: u8,
) -> (String, usize, usize, bool) {
    let mut digits = String::new();
    let mut groups = 0;
    let mut position = start;

    loop {
        if position + group_len > bytes.len() {
            break;
        }
        let group = &bytes[position..position + group_len];
        if !group.iter().all(|byte| byte.is_ascii_hexdigit()) {
            break;
        }
        digits.push_str(&hex_upper(group));
        groups += 1;
        position += group_len;

        if position < bytes.len() && bytes[position] == separator {
            position += 1;
        } else {
            break;
        }
    }

    let trailing = position > start && bytes[position - 1] == separator;
    (digits, groups, position, trailing)
}

fn is_separator(byte: u8) -> bool {
    matches!(byte, b':' | b'-' | b'.')
}

fn hex_upper(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| (*byte as char).to_ascii_uppercase())
        .collect()
}

// 宿主导出符号（包括 `shutdown`）只在 wasm32 目标生成，避免与 Windows 的
// ws2_32 符号冲突，让纯逻辑测试可以在本机运行。
#[cfg(target_arch = "wasm32")]
nyaterm_plugin_api::register_plugin!(MacAddressQuery);

#[cfg(test)]
mod tests {
    use super::*;
    use nyaterm_plugin_api::{Argument, Plugin};

    fn displays(text: &str) -> Vec<String> {
        parse_macs(text).iter().map(MacAddress::display).collect()
    }

    #[test]
    fn parses_supported_formats() {
        assert_eq!(displays("AA:BB:CC:DD:EE:FF"), ["AA:BB:CC:DD:EE:FF"]);
        assert_eq!(displays("aa-bb-cc-dd-ee-ff"), ["AA:BB:CC:DD:EE:FF"]);
        assert_eq!(displays("aabb.ccdd.eeff"), ["AA:BB:CC:DD:EE:FF"]);
        assert_eq!(displays("040e-3c18-cfec"), ["04:0E:3C:18:CF:EC"]);
        assert_eq!(displays("AABB:CCDD:EEFF"), ["AA:BB:CC:DD:EE:FF"]);
    }

    #[test]
    fn extracts_and_deduplicates_from_text() {
        let text = "src=AA:BB:CC:DD:EE:FF, dst=aa-bb-cc-dd-ee-ff; 11-22-33-44-55-66\n\
                    aabb.ccdd.eeff 00:11:22:33:44:55";
        assert_eq!(
            displays(text),
            [
                "AA:BB:CC:DD:EE:FF",
                "11:22:33:44:55:66",
                "00:11:22:33:44:55"
            ]
        );
    }

    #[test]
    fn rejects_invalid_mac_shapes() {
        assert!(displays("hello").is_empty());
        assert!(displays("AA:BB:CC:DD:EE").is_empty());
        assert!(displays("AA:BB:CC:DD:EE:FF:00").is_empty());
        assert!(displays("AABBCCDDEEFF").is_empty());
        assert!(displays("AABBCC").is_empty());
        assert!(displays("AA:BB:CC").is_empty());
        assert!(displays("AABBCCDDEEFF00").is_empty());
        assert!(displays("1234").is_empty());
    }

    #[test]
    fn reads_selection_from_host_context() {
        let context =
            r#"{"session":{"id":"s"},"selection":"E8:0A:B9:12:34:56\n38:E2:CA:12:34:56"}"#;
        assert_eq!(
            selection_text(context),
            "E8:0A:B9:12:34:56\n38:E2:CA:12:34:56"
        );
        assert_eq!(selection_text("plain text"), "plain text");
    }

    fn rows(addresses: &[MacAddress]) -> Vec<Vec<String>> {
        match table_element(addresses) {
            PanelElement::Table { rows, .. } => rows,
            _ => panic!("expected table panel"),
        }
    }

    #[test]
    fn table_contains_known_and_unknown_vendors() {
        assert_eq!(
            rows(&parse_macs("E8:0A:B9:12:34:56 99:99:99:12:34:56")),
            vec![
                vec![
                    "E8:0A:B9:12:34:56".to_string(),
                    "Cisco Systems, Inc".to_string()
                ],
                vec!["99:99:99:12:34:56".to_string(), "未收录".to_string()],
            ]
        );
        assert_eq!(
            rows(&parse_macs("38:E2:CA:12:34:56")),
            vec![vec![
                "38:E2:CA:12:34:56".to_string(),
                "Katun Corporation".to_string()
            ]]
        );
    }

    #[test]
    fn panel_request_targets_table_panel() {
        let HostRequest::ShowPanel {
            id,
            title,
            elements,
            session,
        } = panel_request(&parse_macs("38:E2:CA:12:34:56"))
        else {
            panic!("expected show panel request");
        };
        assert_eq!(id, PANEL_ID);
        assert_eq!(title, "MAC 地址查询");
        assert!(session.is_none());
        assert!(matches!(
            elements.as_slice(),
            [PanelElement::Table { columns, .. }]
                if columns == &["MAC 地址".to_string(), "厂商".to_string()]
        ));
    }

    fn input(text: Option<&str>, mac: Option<&str>) -> ActionInput {
        ActionInput {
            action: ACTION_LOOKUP.into(),
            arguments: mac
                .map(|value| {
                    vec![Argument {
                        name: "mac".into(),
                        value: Value::Text(value.into()),
                    }]
                })
                .unwrap_or_default(),
            text: text.map(str::to_owned),
        }
    }

    fn text_of(result: ActionResult) -> String {
        match result {
            ActionResult::Text(text) => text,
            _ => panic!("unexpected result"),
        }
    }

    #[test]
    fn invoke_reads_terminal_selection() {
        let mut plugin = MacAddressQuery;
        let context =
            r#"{"session":{"id":"s"},"selection":"E8:0A:B9:12:34:56, 38:E2:CA:12:34:56"}"#;
        let result = plugin.invoke(input(Some(context), None)).unwrap();
        assert_eq!(text_of(result), "");
        assert_eq!(
            rows(&parse_macs("E8:0A:B9:12:34:56 38:E2:CA:12:34:56")),
            vec![
                vec![
                    "E8:0A:B9:12:34:56".to_string(),
                    "Cisco Systems, Inc".to_string()
                ],
                vec![
                    "38:E2:CA:12:34:56".to_string(),
                    "Katun Corporation".to_string()
                ],
            ]
        );
    }

    #[test]
    fn invoke_accepts_explicit_mac_parameter() {
        let mut plugin = MacAddressQuery;
        let result = plugin.invoke(input(None, Some("aabb.ccdd.eeff"))).unwrap();
        assert_eq!(text_of(result), "");
        assert_eq!(
            rows(&parse_macs("aabb.ccdd.eeff")),
            vec![vec!["AA:BB:CC:DD:EE:FF".to_string(), "未收录".to_string()]]
        );
    }

    #[test]
    fn invoke_rejects_compact_forms() {
        let mut plugin = MacAddressQuery;
        for value in ["AABBCCDDEEFF", "AABBCC", "AA:BB:CC"] {
            let error = plugin.invoke(input(None, Some(value))).unwrap_err();
            assert!(matches!(error.kind, ErrorKind::InvalidInput));
            assert!(error.message.contains("无法从输入中解析"));
            assert!(error.message.contains("AA:BB:CC:DD:EE:FF"));
        }
    }

    #[test]
    fn invoke_reports_missing_mac_in_selection() {
        let mut plugin = MacAddressQuery;
        let error = plugin
            .invoke(input(Some(r#"{"selection":"no addresses here"}"#), None))
            .unwrap_err();
        assert!(matches!(error.kind, ErrorKind::InvalidInput));
        assert!(error.message.contains("未找到"));
    }

    #[test]
    fn invoke_reports_empty_input() {
        let mut plugin = MacAddressQuery;
        let error = plugin.invoke(input(None, None)).unwrap_err();
        assert!(matches!(error.kind, ErrorKind::InvalidInput));
        assert!(error.message.contains("请先"));
    }
}
