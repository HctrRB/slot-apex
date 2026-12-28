use slot_power::{usb_card, SOUND_CARDS};

pub fn present_usb_card() -> Option<u32> {
    std::fs::read_to_string(SOUND_CARDS)
        .ok()
        .as_deref()
        .and_then(usb_card)
}

pub fn devices(usb: Option<u32>, fallback: &[&str]) -> Vec<String> {
    match usb {
        Some(n) => vec![format!("plughw:{n},0")],
        None => fallback.iter().map(|d| d.to_string()).collect(),
    }
}

/// Builds the ordered ALSA PCM candidate list, preferring BlueALSA A2DP when
/// Bluetooth headphones/earbuds are connected, then USB audio, then local speaker/jack.
pub fn devices_with_bt(bt_mac: Option<&str>, usb: Option<u32>, fallback: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(mac) = bt_mac.filter(|m| crate::bt::valid_mac(m)) {
        out.push(format!("plug:bluealsa:DEV={mac},PROFILE=a2dp"));
        out.push(format!("bluealsa:DEV={mac},PROFILE=a2dp"));
    }
    out.extend(devices(usb, fallback));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bluetooth_a2dp_is_tried_before_usb_and_speaker() {
        let list = devices_with_bt(Some("AA:BB:CC:DD:EE:FF"), Some(1), &["default", "hw:0,0"]);
        assert_eq!(
            list,
            vec![
                "plug:bluealsa:DEV=AA:BB:CC:DD:EE:FF,PROFILE=a2dp",
                "bluealsa:DEV=AA:BB:CC:DD:EE:FF,PROFILE=a2dp",
                "plughw:1,0",
            ]
        );
        let fallback = devices_with_bt(Some("invalid"), None, &["default", "hw:0,0"]);
        assert_eq!(fallback, vec!["default", "hw:0,0"]);
    }
}
