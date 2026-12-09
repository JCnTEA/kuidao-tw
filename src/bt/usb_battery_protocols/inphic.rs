//! 英菲克 IN10（2.4G 8K 接收器）的只讀被動電量監聽。
//!
//! 幀格式和裝置型別碼參考 InphicBatteryTray（MIT），並由 Windows 11 實機抓包驗證。
//! https://github.com/Tan-TanZi/InphicBatteryTray
//!
//! 完整許可宣告見 THIRD_PARTY_NOTICES.txt。

use super::super::usb_hid;
use std::time::{Duration, Instant};

const REPORT_LEN: usize = 5;
const REPORT_ID: u8 = 0x03;
// 滑鼠線上時約每 2 秒主動廣播一次電量，3 秒視窗可穩定捕獲一幀。
const PASSIVE_TIMEOUT: Duration = Duration::from_millis(3_000);

pub(super) fn read_in10(instance: &str) -> Option<(u8, Option<bool>)> {
    let mut matches = usb_hid::collections(instance).into_iter().filter(|c| {
        (c.interface, c.usage_page, c.usage) == (Some(2), 0x000a, 0x0000)
            && c.input_len == REPORT_LEN
            && c.supports_report(REPORT_ID, false)
    });
    let collection = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let mut handle = collection.open_read_only()?;
    let deadline = Instant::now() + PASSIVE_TIMEOUT;
    while Instant::now() < deadline {
        let reply = handle.read(deadline)?;
        if let Some(reading) = parse_in10(&reply) {
            return Some(reading);
        }
    }
    None
}

fn parse_in10(report: &[u8]) -> Option<(u8, Option<bool>)> {
    if report.len() != REPORT_LEN {
        return None;
    }
    match report {
        [REPORT_ID, 0x73 | 0x90 | 0x93 | 0x95 | 0x98 | 0x99, 0x40 | 0x41, charge, level @ 0..=100] =>
        {
            let charging = match *charge {
                1 => Some(false),
                2 | 3 => Some(true),
                _ => None,
            };
            Some((*level, charging))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inphic_in10_parses_captured_reports_and_rejects_noise() {
        // Windows 11 實測 1D57:FA65 抓包樣本（50%，未充電）。
        assert_eq!(
            parse_in10(&[0x03, 0x93, 0x40, 0x01, 0x32]),
            Some((50, Some(false)))
        );
        // 充電與不同裝置型別碼。
        assert_eq!(
            parse_in10(&[0x03, 0x93, 0x41, 0x02, 0x64]),
            Some((100, Some(true)))
        );
        assert_eq!(
            parse_in10(&[0x03, 0x98, 0x40, 0x03, 0x50]),
            Some((80, Some(true)))
        );
        assert_eq!(parse_in10(&[0x03, 0x95, 0x40, 0x00, 0x00]), Some((0, None)));

        assert_eq!(parse_in10(&[0x04, 0x93, 0x40, 0x01, 0x32]), None);
        assert_eq!(parse_in10(&[0x03, 0x80, 0x40, 0x01, 0x32]), None);
        assert_eq!(parse_in10(&[0x03, 0x93, 0x20, 0x01, 0x32]), None);
        assert_eq!(parse_in10(&[0x03, 0x93, 0x40, 0x01, 0x65]), None);
        assert_eq!(parse_in10(&[0x03, 0x93, 0x40, 0x01]), None);
        assert_eq!(parse_in10(&[0x03, 0x93, 0x40, 0x01, 0x32, 0x00]), None);
    }
}
