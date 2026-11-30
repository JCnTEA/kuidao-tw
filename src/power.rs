//! 效能模式與低功耗硬體判斷。
//!
//! 這裡只做兩件事：辨識低功耗處理器（目前以 Intel Core i3 為主），以及把
//! 「自動／完整／省電」換成統一的幀率節奏。實際的電池狀態由外殼每幀傳入，
//! 不把使用者隱私或硬體序號寫進設定。

use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PowerMode {
    /// i3 或筆電自動使用省電節奏，其餘維持完整效能。
    #[default]
    Auto,
    Full,
    Eco,
}

impl PowerMode {
    pub fn parse(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "full" | "1" => Self::Full,
            "eco" | "2" => Self::Eco,
            _ => Self::Auto,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Full => "full",
            Self::Eco => "eco",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自動",
            Self::Full => "完整效能",
            Self::Eco => "省電優先",
        }
    }

    /// `laptop` 是「這台機器有電池」；只要使用者選自動，筆電就套用省電節奏。
    pub fn eco(self, laptop: bool) -> bool {
        match self {
            Self::Auto => laptop || low_power_cpu(),
            Self::Full => false,
            Self::Eco => true,
        }
    }
}

/// 目前處理器是否屬於需要優先省電的等級。
pub fn low_power_cpu() -> bool {
    static LOW: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LOW.get_or_init(|| classify_cpu_name(cpu_name()))
}

pub fn cpu_name() -> &'static str {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(read_cpu_name)
}

fn classify_cpu_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    // 只認處理器型號，不把任意含 i3 的字串都當成低階機。
    lower.contains("core(tm) i3") || lower.contains("core i3")
        || lower.contains("i3-") || lower.contains("i3 ")
        || lower.split(|c: char| !c.is_ascii_alphanumeric()).any(|part| part == "i3")
}

/// 依目前畫面需求回傳基礎幀間隔；`eco` 時互動與環境動畫都降一級。
pub fn frame_interval(
    eco: bool,
    transitioning: bool,
    ambient: bool,
    pet_visible: bool,
    pet_sleeping: bool,
) -> Duration {
    let seconds = if eco {
        if transitioning {
            1.0 / 30.0
        } else if ambient {
            1.0 / 15.0
        } else if pet_visible {
            if pet_sleeping { 0.12 } else { 0.1 }
        } else {
            2.0
        }
    } else if transitioning {
        1.0 / 60.0
    } else if ambient {
        1.0 / 30.0
    } else if pet_visible {
        if pet_sleeping { 0.1 } else { 0.05 }
    } else {
        1.0
    };
    Duration::from_secs_f64(seconds)
}

#[cfg(windows)]
fn read_cpu_name() -> String {
    use windows::{
        core::w,
        Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ},
    };

    let key = w!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0");
    let value = w!("ProcessorNameString");
    let mut size = 0u32;
    if unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, value, RRF_RT_REG_SZ, None, None, Some(&mut size)) }.is_err() {
        return String::new();
    }
    let mut bytes = vec![0u8; size as usize];
    if unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key,
            value,
            RRF_RT_REG_SZ,
            None,
            Some(bytes.as_mut_ptr().cast()),
            Some(&mut size),
        )
    }
    .is_err()
    {
        return String::new();
    }
    let units: Vec<u16> = bytes[..size as usize]
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|unit| *unit != 0)
        .collect();
    String::from_utf16_lossy(&units).trim().to_string()
}

#[cfg(not(windows))]
fn read_cpu_name() -> String {
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_intel_core_i3_but_not_unrelated_names() {
        for name in [
            "Intel(R) Core(TM) i3-10110U CPU @ 2.10GHz",
            "Intel(R) Core(TM) i3 12100",
            "12th Gen Intel(R) Core(TM) i3-1215U",
        ] {
            assert!(classify_cpu_name(name), "{name}");
        }
        for name in ["Intel(R) Core(TM) i5-1240P", "AMD Ryzen 5 5600U", ""] {
            assert!(!classify_cpu_name(name), "{name}");
        }
    }

    #[test]
    fn automatic_mode_turns_on_for_laptops_or_i3() {
        assert!(PowerMode::Auto.eco(true));
        assert!(!PowerMode::Full.eco(true));
        assert!(PowerMode::Eco.eco(false));
        assert_eq!(PowerMode::parse("eco"), PowerMode::Eco);
        assert_eq!(PowerMode::parse("full"), PowerMode::Full);
        assert_eq!(PowerMode::parse("unknown"), PowerMode::Auto);
    }

    #[test]
    fn eco_frames_are_always_lower_than_full_frames() {
        let cases = [
            (true, false, false, false, false),
            (false, true, false, false, false),
            (false, false, true, false, false),
            (false, false, false, true, false),
            (false, false, false, true, true),
            (false, false, false, false, true),
        ];
        for (transitioning, ambient, pet, sleeping, _) in cases {
            let full = frame_interval(false, transitioning, ambient, pet, sleeping);
            let eco = frame_interval(true, transitioning, ambient, pet, sleeping);
            assert!(eco >= full, "省電幀間隔不應更短：{eco:?} < {full:?}");
        }
        assert_eq!(frame_interval(true, false, false, false, false), Duration::from_secs(2));
    }
}
