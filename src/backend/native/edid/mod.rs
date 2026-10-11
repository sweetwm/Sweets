//! the connector's EDID, parsed for the identity a monitor rule can name and
//! the colour support HDR needs

mod color;

pub(super) use color::ColorCharacteristics;
#[cfg(test)]
pub(super) use color::HdrStaticMetadata;

use smithay::reexports::drm::control::{Device as ControlDevice, connector, property};
use tracing::debug;

const BLOCK_LEN: usize = 128;
const PROPERTY_NAME: &[u8] = b"EDID";
const HEADER: [u8; 8] = [0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00];
const DESCRIPTOR_OFFSETS: [usize; 4] = [54, 72, 90, 108];
const DESCRIPTOR_LEN: usize = 18;
const TAG_SERIAL: u8 = 0xff;
const TAG_NAME: u8 = 0xfc;
/// a descriptor's 13-byte text payload, plus room for a continued monitor name
const TEXT_LIMIT: usize = 64;

/// the identity a monitor publishes about itself
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct EdidIdentity {
    pub(super) make: Option<String>,
    pub(super) model: Option<String>,
    pub(super) serial: Option<String>,
}

#[derive(Default)]
pub(super) struct Edid {
    pub(super) identity: EdidIdentity,
    pub(super) color: ColorCharacteristics,
}

/// reads the connector's EDID blob once for both identity and colour
pub(super) fn read(device: &impl ControlDevice, handle: connector::Handle, name: &str) -> Edid {
    match blob(device, handle) {
        Ok(Some(blob)) => match parse(&blob) {
            Some(identity) => Edid {
                identity,
                color: color::parse(&blob),
            },
            None => {
                debug!(
                    connector = name,
                    "connector EDID is not a readable base block"
                );
                Edid::default()
            }
        },
        Ok(None) => {
            debug!(connector = name, "connector exposes no EDID property");
            Edid::default()
        }
        Err(error) => {
            debug!(connector = name, %error, "failed to read the connector EDID");
            Edid::default()
        }
    }
}

fn blob(
    device: &impl ControlDevice,
    handle: connector::Handle,
) -> std::io::Result<Option<Vec<u8>>> {
    for (property, value) in device.get_properties(handle)? {
        let info = device.get_property(property)?;
        if info.name().to_bytes() != PROPERTY_NAME {
            continue;
        }
        let property::Value::Blob(blob) = info.value_type().convert_value(value) else {
            return Ok(None);
        };
        // a connector with no monitor attached reports a zero blob id
        return if blob == 0 {
            Ok(None)
        } else {
            device.get_property_blob(blob).map(Some)
        };
    }
    Ok(None)
}

/// reads make, model and serial out of an EDID base block
pub(super) fn parse(blob: &[u8]) -> Option<EdidIdentity> {
    let block = blob.get(..BLOCK_LEN)?;
    if block.get(..HEADER.len())? != HEADER {
        return None;
    }
    Some(EdidIdentity {
        make: manufacturer(block),
        model: descriptor_text(block, TAG_NAME).or_else(|| product_code(block)),
        serial: descriptor_text(block, TAG_SERIAL).or_else(|| numeric_serial(block)),
    })
}

/// decodes the three 5-bit letters packed into the big-endian manufacturer word
fn manufacturer(block: &[u8]) -> Option<String> {
    let id = u16::from_be_bytes([*block.get(8)?, *block.get(9)?]);
    let letter = |shift: u16| {
        let code = ((id >> shift) & 0x1f) as u8;
        (1..=26).contains(&code).then(|| (b'A' + code - 1) as char)
    };
    let code: String = [letter(10)?, letter(5)?, letter(0)?].iter().collect();
    Some(code)
}

fn product_code(block: &[u8]) -> Option<String> {
    let code = u16::from_le_bytes([*block.get(10)?, *block.get(11)?]);
    (code != 0).then(|| format!("0x{code:04X}"))
}

fn numeric_serial(block: &[u8]) -> Option<String> {
    let serial = u32::from_le_bytes([
        *block.get(12)?,
        *block.get(13)?,
        *block.get(14)?,
        *block.get(15)?,
    ]);
    (serial != 0).then(|| serial.to_string())
}

/// joins every display descriptor carrying tag, which is how a name too long
/// for one descriptor is continued into the next
fn descriptor_text(block: &[u8], tag: u8) -> Option<String> {
    let mut text = String::new();
    for offset in DESCRIPTOR_OFFSETS {
        let descriptor = block.get(offset..offset + DESCRIPTOR_LEN)?;
        if descriptor[0..3] != [0, 0, 0] || descriptor[4] != 0 || descriptor[3] != tag {
            continue;
        }
        for &byte in &descriptor[5..DESCRIPTOR_LEN] {
            if byte == 0x0a || text.len() == TEXT_LIMIT {
                break;
            }
            // a hostile or broken EDID must not put control bytes into a log
            // line or an IPC snapshot
            if byte.is_ascii_graphic() || byte == b' ' {
                text.push(byte as char);
            }
        }
    }
    let text = text.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::{BLOCK_LEN, DESCRIPTOR_LEN, EdidIdentity, HEADER, parse};

    fn block(manufacturer: u16, product: u16, serial: u32, descriptors: &[(u8, &str)]) -> Vec<u8> {
        let mut block = vec![0u8; BLOCK_LEN];
        block[..HEADER.len()].copy_from_slice(&HEADER);
        block[8..10].copy_from_slice(&manufacturer.to_be_bytes());
        block[10..12].copy_from_slice(&product.to_le_bytes());
        block[12..16].copy_from_slice(&serial.to_le_bytes());
        for (index, (tag, text)) in descriptors.iter().enumerate() {
            let offset = super::DESCRIPTOR_OFFSETS[index];
            let descriptor = &mut block[offset..offset + DESCRIPTOR_LEN];
            descriptor.fill(0x20);
            descriptor[0..3].fill(0);
            descriptor[3] = *tag;
            descriptor[4] = 0;
            let bytes = text.as_bytes();
            descriptor[5..5 + bytes.len()].copy_from_slice(bytes);
            if 5 + bytes.len() < DESCRIPTOR_LEN {
                descriptor[5 + bytes.len()] = 0x0a;
            }
        }
        block
    }

    const DELL: u16 = (4 << 10) | (5 << 5) | 12;

    #[test]
    fn descriptors_supply_identity_and_numeric_fields_are_the_fallback() {
        let named = parse(&block(
            DELL,
            0x4231,
            0x0102_0304,
            &[
                (super::TAG_NAME, "DELL U2723QE"),
                (super::TAG_SERIAL, "9ABC1"),
            ],
        ));
        assert_eq!(
            named,
            Some(EdidIdentity {
                make: Some("DEL".to_owned()),
                model: Some("DELL U2723QE".to_owned()),
                serial: Some("9ABC1".to_owned()),
            })
        );

        // a monitor with no text descriptors still identifies itself
        let bare = parse(&block(DELL, 0x4231, 0x0102_0304, &[]));
        assert_eq!(
            bare,
            Some(EdidIdentity {
                make: Some("DEL".to_owned()),
                model: Some("0x4231".to_owned()),
                serial: Some("16909060".to_owned()),
            })
        );

        // zero is absence, not a serial of "0"
        let anonymous = parse(&block(DELL, 0, 0, &[]));
        assert_eq!(
            anonymous,
            Some(EdidIdentity {
                make: Some("DEL".to_owned()),
                model: None,
                serial: None,
            })
        );
    }

    #[test]
    fn a_blob_that_is_not_an_edid_base_block_is_rejected() {
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[0u8; BLOCK_LEN]), None);
        // truncated below one block, header intact
        let short = block(DELL, 1, 1, &[]);
        assert_eq!(parse(&short[..BLOCK_LEN - 1]), None);
    }

    #[test]
    fn hostile_descriptor_text_cannot_reach_a_log_line() {
        let mut hostile = block(DELL, 0, 0, &[(super::TAG_NAME, "ok")]);
        let offset = super::DESCRIPTOR_OFFSETS[0];
        // control bytes and a high byte in place of the name
        hostile[offset + 5] = 0x07;
        hostile[offset + 6] = 0x1b;
        hostile[offset + 7] = 0xff;
        let identity = parse(&hostile).unwrap_or_default();
        assert_eq!(identity.model.as_deref(), None);

        // an out-of-range letter code makes the whole manufacturer absent
        let invalid = block(0, 1, 1, &[]);
        assert_eq!(parse(&invalid).unwrap_or_default().make, None);
    }

    #[test]
    fn a_name_continued_into_a_second_descriptor_is_joined() {
        let long = parse(&block(
            DELL,
            1,
            1,
            &[
                (super::TAG_NAME, "THIRTEEN CHAR"),
                (super::TAG_NAME, "S AND MORE"),
            ],
        ));
        assert_eq!(
            long.unwrap_or_default().model.as_deref(),
            Some("THIRTEEN CHARS AND MORE")
        );
    }

    /// base blocks read from two real panels on the development rig, with only
    /// the serial descriptor text replaced. A fixture this file wrote proves
    /// the parser reads its own output; these prove it reads a monitor
    const LG_ULTRAFINE: &str = concat!(
        "00ffffffffffff001e6d9d5ce55b06000423010380462878ea21a5aa534da625",
        "0e5054210800d1c0614045400101010101010101010108e80030f2705a80b058",
        "8a00b9882100001e000000fd00283c1e873c000a202020202020000000fc004c",
        "4720554c54524146494e450a000000ff004141413030303041414141300a0180",
    );
    const DELL_S2719DGF: &str = concat!(
        "00ffffffffffff0010ace6d055523430121d0104a53c2278fb6ce5a55550a023",
        "0b5054a54b008100b300d100714fa9408180d1c00101565e00a0a0a029503020",
        "350055502100001a000000ff00424242303030300a2020202020000000fc0053",
        "323731394447460a20202020000000fd002890e6e63c010a20202020202001ba",
    );

    fn decode(hex: &str) -> Vec<u8> {
        hex.as_bytes()
            .chunks(2)
            .filter_map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
            .collect()
    }

    #[test]
    fn real_panels_identify_themselves() {
        assert_eq!(
            parse(&decode(LG_ULTRAFINE)),
            Some(EdidIdentity {
                make: Some("GSM".to_owned()),
                model: Some("LG ULTRAFINE".to_owned()),
                serial: Some("AAA0000AAAA0".to_owned()),
            })
        );
        assert_eq!(
            parse(&decode(DELL_S2719DGF)),
            Some(EdidIdentity {
                make: Some("DEL".to_owned()),
                model: Some("S2719DGF".to_owned()),
                serial: Some("BBB0000".to_owned()),
            })
        );
    }
}
