//! 极速 MAC OUI 厂商查询模块。
//!
//! 数据源：IEEE MA-L（OUI）注册表，40158 条记录。
//! 格式：`oui.bin` 被 `include_bytes!` 在编译期嵌入二进制，运行时零文件依赖。
//! 查询：前缀按升序排序 + 二分查找，O(log n) ≈ 16 次比较，亚微秒级。

/// `oui.bin` 文件头
const MAGIC: [u8; 4] = *b"OUIB";

/// 编译期嵌入的数据（跟随可执行文件，无需运行时读取磁盘）。
static DATA: &[u8] = include_bytes!("oui.bin");

/// 从完整 MAC 地址中读取 OUI 前缀（24 位）。
/// 兼容 "E8:0A:B9:12:34:56"、"E8-0A-B9-12-34-56"、"aabb.ccdd.eeff" 等带分隔符写法。
pub fn parse_prefix(mac: &str) -> Option<u32> {
    let clean: String = mac
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect::<String>()
        .to_ascii_uppercase();
    if clean.len() < 12 {
        return None;
    }
    u32::from_str_radix(&clean[..6], 16).ok()
}

/// 读取小端 u32。
#[inline]
fn le_u32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

/// 根据 24 位前缀二分查找，返回组织名（`Option<&str>`，零拷贝）。
pub fn lookup_prefix(prefix: u32) -> Option<&'static str> {
    if DATA.len() < 8 || DATA[..4] != MAGIC {
        return None;
    }
    let count = le_u32(&DATA[4..8]) as usize;
    let entries_start = 8usize;
    let blob_start = entries_start + count * 8;

    let get_entry = |i: usize| -> (u32, u32) {
        let s = entries_start + i * 8;
        (le_u32(&DATA[s..s + 4]), le_u32(&DATA[s + 4..s + 8]))
    };

    // 二分查找
    let (mut lo, mut hi) = (0usize, count);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let (p, _) = get_entry(mid);
        if p < prefix {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    if lo >= count {
        return None;
    }
    let (p, offset) = get_entry(lo);
    if p != prefix {
        return None;
    }

    // 字符串长度 = 下一条目的 offset - 当前 offset（最后一条到 blob 末尾）
    let start = blob_start + offset as usize;
    let end = if lo + 1 < count {
        blob_start + get_entry(lo + 1).1 as usize
    } else {
        DATA.len()
    };
    if start >= end {
        return None;
    }
    // 去掉末尾 NUL
    let mut slice = &DATA[start..end];
    if slice.last() == Some(&0) {
        slice = &slice[..slice.len() - 1];
    }
    // blob 由 Python `str.encode('utf-8')` 生成，保证合法 UTF-8，故可零拷贝直接借用。
    // 用 from_utf8 而非 from_utf8_lossy：命中即借用静态数据，不分配、不泄漏。
    std::str::from_utf8(slice).ok()
}

/// 便捷入口：直接传入一个 MAC 地址或前缀字符串，返回厂商名。
pub fn lookup_mac(mac: &str) -> Option<&'static str> {
    let p = parse_prefix(mac)?;
    lookup_prefix(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_formats() {
        assert_eq!(parse_prefix("E8:0A:B9:12:34:56"), Some(0xE80AB9));
        assert_eq!(parse_prefix("E8-0A-B9-12-34-56"), Some(0xE80AB9));
        assert_eq!(parse_prefix("66a7.96ed.c5ef"), Some(0x66A796));
        assert_eq!(parse_prefix("040e-3c18-cfec"), Some(0x040E3C));
        assert_eq!(parse_prefix("E8:0A:B9"), None);
        assert_eq!(parse_prefix("1234"), None);
    }

    #[test]
    fn lookup_known() {
        // 来自原始 CSV 的真实记录
        assert_eq!(lookup_mac("E8:0A:B9:12:34:56"), Some("Cisco Systems, Inc"));
        assert_eq!(
            lookup_mac("286FB9:00:00:00"),
            Some("Nokia Shanghai Bell Co., Ltd.")
        );
        assert_eq!(lookup_mac("38:E2:CA:12:34:56"), Some("Katun Corporation"));
    }

    #[test]
    fn lookup_missing() {
        assert_eq!(lookup_mac("99:99:99:12:34:56"), None); // 0x999999 不在表中
        assert_eq!(lookup_mac("garbage"), None);
    }
}
