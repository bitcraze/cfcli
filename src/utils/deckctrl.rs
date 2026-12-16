use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

/// Size of the product name field in the deck info page. The last byte is
/// reserved for the null terminator, so [`NAME_MAX_CHARS`] characters fit.
/// See the "Deck Information Format" table in the crazyflie-firmware docs
/// (`docs/functional-areas/deckctrl_protocol.md`).
pub const NAME_FIELD_LEN: usize = 15;

/// Longest product name that can be stored in the deck info page.
pub const NAME_MAX_CHARS: usize = NAME_FIELD_LEN - 1;

/// Size of the deck info block, at the start of the DeckCtrl ROM.
pub const INFO_BLOCK_LEN: usize = 0x20;

/// Size of the ROM partition table area, at 0x0020.
pub const PARTITION_AREA_LEN: usize = 2016;

/// Bytes a partition adds around its data: length (2), type (4), CRC (4).
const PARTITION_OVERHEAD: usize = 10;

/// Longest platform name in a `PLAT` partition.
pub const PLATFORM_ID_MAX_LEN: usize = 15;

/// DeckCtrl I2C addresses, which a link on the deck I2C bus must not use.
const DECKCTRL_I2C_ADDRESSES: std::ops::RangeInclusive<u8> = 0x41..=0x4F;

/// A partition of the DeckCtrl ROM partition table, as written in the deck
/// configuration file. See "ROM partitions" in the crazyflie-firmware docs
/// (`docs/functional-areas/deckctrl_protocol.md`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", deny_unknown_fields)]
pub enum Partition {
  /// Platform partition: the deck's platform and its pin mapping.
  #[serde(rename = "PLAT")]
  Platform {
    /// Platform name, for example `QCC-1`.
    platform: String,
    pins: Vec<PlatformPin>,
    /// Platform options, defined by the platform's specification.
    #[serde(default)]
    options: Vec<u8>,
  },
  /// Link partition: where the deck firmware exposes a link.
  #[serde(rename = "LINK")]
  Link {
    protocol: LinkProtocol,
    port: LinkPort,
    /// Bit rate, for UART ports (including a UART provided by the platform).
    baud: Option<u32>,
    /// 7-bit I2C address, for the I2C port.
    address: Option<u8>,
  },
  /// Any other partition, written as is. `code` is the four-character type
  /// and `data` everything between the type and the CRC, format byte
  /// included. Meant for experiments, which use lowercase codes.
  #[serde(rename = "raw")]
  Raw { code: String, data: Vec<u8> },
}

/// A pin entry of a `PLAT` partition.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlatformPin {
  /// Role code defined by the platform, 1 to 4 characters, padded with
  /// spaces (`PWR` is stored as `PWR `).
  pub role: String,
  /// GPIO number, as used by this deck's DeckCtrl.
  pub gpio: u8,
  /// The signal is active low on this board.
  #[serde(default)]
  pub active_low: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkProtocol {
  Syslink2,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkPort {
  /// The port provided by the platform, for example the UART QCC-1 selects.
  Platform,
  Uart1,
  Uart2,
  I2c,
}

const PARTITION_FORMAT: u8 = 1;
const LINK_PROTOCOL_SYSLINK2: u8 = 0x01;

/// CRC-32 as computed by zlib's `crc32()` (IEEE 802.3, reflected).
fn crc32(data: &[u8]) -> u32 {
  let mut crc = 0xFFFF_FFFFu32;
  for &byte in data {
    crc ^= byte as u32;
    for _ in 0..8 {
      let mask = (crc & 1).wrapping_neg();
      crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
    }
  }
  !crc
}

/// A four-character code: 1 to 4 printable ASCII characters, padded with
/// spaces.
fn four_char_code(code: &str, what: &str) -> Result<[u8; 4]> {
  if code.is_empty() || code.len() > 4 || !code.bytes().all(|b| (0x20..0x7F).contains(&b)) {
    bail!("{} \"{}\" must be 1 to 4 printable ASCII characters", what, code);
  }
  let mut bytes = [b' '; 4];
  bytes[..code.len()].copy_from_slice(code.as_bytes());
  Ok(bytes)
}

impl Partition {
  fn type_code(&self) -> Result<[u8; 4]> {
    match self {
      Partition::Platform { .. } => Ok(*b"PLAT"),
      Partition::Link { .. } => Ok(*b"LINK"),
      Partition::Raw { code, .. } => {
        if code.len() != 4 {
          bail!("raw partition type \"{}\" must be exactly 4 characters", code);
        }
        four_char_code(code, "raw partition type")
      }
    }
  }

  /// The partition data: everything between the type and the CRC.
  fn data(&self) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    match self {
      Partition::Platform { platform, pins, options } => {
        if platform.is_empty()
          || platform.len() > PLATFORM_ID_MAX_LEN
          || !platform.bytes().all(|b| (0x21..0x7F).contains(&b))
        {
          bail!(
            "platform \"{}\" must be 1 to {} printable ASCII characters without spaces",
            platform,
            PLATFORM_ID_MAX_LEN
          );
        }
        if pins.len() > u8::MAX as usize {
          bail!("platform {} has too many pins", platform);
        }
        if options.len() > u8::MAX as usize {
          bail!("platform {} options are longer than {} bytes", platform, u8::MAX);
        }
        let mut roles = Vec::new();
        let mut gpios = Vec::new();
        data.push(PARTITION_FORMAT);
        data.push(platform.len() as u8);
        data.extend_from_slice(platform.as_bytes());
        data.push(pins.len() as u8);
        for pin in pins {
          let role = four_char_code(&pin.role, "pin role")?;
          if roles.contains(&role) {
            bail!("pin role \"{}\" is mapped more than once", pin.role);
          }
          if gpios.contains(&pin.gpio) {
            bail!("GPIO {} is used by more than one pin role", pin.gpio);
          }
          roles.push(role);
          gpios.push(pin.gpio);
          data.extend_from_slice(&role);
          data.push(pin.gpio);
          data.push(if pin.active_low { 0x01 } else { 0x00 });
        }
        data.push(options.len() as u8);
        data.extend_from_slice(options);
      }
      Partition::Link { protocol, port, baud, address } => {
        data.push(PARTITION_FORMAT);
        data.push(match protocol {
          LinkProtocol::Syslink2 => LINK_PROTOCOL_SYSLINK2,
        });
        match port {
          LinkPort::Platform | LinkPort::Uart1 | LinkPort::Uart2 => {
            if address.is_some() {
              bail!("an I2C address is only valid for a link on the i2c port");
            }
            let Some(baud) = baud else {
              bail!("a link on a UART port needs a baud rate");
            };
            data.push(match port {
              LinkPort::Platform => 0x00,
              LinkPort::Uart1 => 0x01,
              _ => 0x02,
            });
            data.extend_from_slice(&baud.to_le_bytes());
          }
          LinkPort::I2c => {
            if baud.is_some() {
              bail!("a baud rate is only valid for a link on a UART port");
            }
            let Some(address) = *address else {
              bail!("a link on the i2c port needs an address");
            };
            if address > 0x7F {
              bail!("I2C address 0x{:02X} is not a 7-bit address", address);
            }
            if DECKCTRL_I2C_ADDRESSES.contains(&address) {
              bail!("I2C address 0x{:02X} is reserved for DeckCtrl (0x41 to 0x4F)", address);
            }
            data.push(0x03);
            data.push(address);
          }
        }
      }
      Partition::Raw { data: raw, .. } => {
        data.extend_from_slice(raw);
      }
    }
    Ok(data)
  }

  /// The partition as stored in the table: length, type, data, CRC.
  pub fn to_bytes(&self) -> Result<Vec<u8>> {
    let type_code = self.type_code()?;
    let data = self.data()?;
    let length = data.len() + PARTITION_OVERHEAD;
    if length > PARTITION_AREA_LEN {
      bail!("partition is {} bytes, more than the {} bytes table", length, PARTITION_AREA_LEN);
    }
    let mut bytes = Vec::with_capacity(length);
    bytes.extend_from_slice(&(length as u16).to_le_bytes());
    bytes.extend_from_slice(&type_code);
    bytes.extend_from_slice(&data);
    let crc = crc32(&bytes);
    bytes.extend_from_slice(&crc.to_le_bytes());
    Ok(bytes)
  }
}

/// The ROM partition table: every partition, then the 0x0000 terminator.
pub fn partition_table(partitions: &[Partition]) -> Result<Vec<u8>> {
  let platforms = partitions
    .iter()
    .filter(|p| matches!(p, Partition::Platform { .. }))
    .count();
  if platforms > 1 {
    bail!("a deck has at most one PLAT partition, found {}", platforms);
  }
  let platform_link = partitions
    .iter()
    .any(|p| matches!(p, Partition::Link { port: LinkPort::Platform, .. }));
  if platform_link && platforms == 0 {
    bail!("a link on the platform port needs a PLAT partition");
  }

  let mut bytes = Vec::new();
  for partition in partitions {
    bytes.extend_from_slice(&partition.to_bytes()?);
  }
  bytes.extend_from_slice(&[0x00, 0x00]);
  if bytes.len() > PARTITION_AREA_LEN {
    bail!(
      "partition table is {} bytes, more than the {} bytes available",
      bytes.len(),
      PARTITION_AREA_LEN
    );
  }
  Ok(bytes)
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DeckConfig {
  pub version_major: u8,
  pub version_minor: u8,
  pub vid: u8,
  pub pid: u8,
  pub rev: char,
  pub name: String,
  pub manufactured: Option<String>,
  #[serde(default)]
  pub partitions: Vec<Partition>,
}

impl DeckConfig {
  pub fn from_yaml(path: String) -> Result<DeckConfig, anyhow::Error> {
    let content = std::fs::read_to_string(path)?;
    let cfg: DeckConfig = serde_yaml::from_str(&content)?;
    Ok(cfg)
  }

  /// The name as it will be stored in the info page: at most
  /// [`NAME_MAX_CHARS`] bytes, backed off to a character boundary so the
  /// field is always null terminated and stays valid UTF-8.
  pub fn stored_name(&self) -> &str {
    let mut end = std::cmp::min(NAME_MAX_CHARS, self.name.len());
    while !self.name.is_char_boundary(end) {
      end -= 1;
    }
    &self.name[..end]
  }

  /// A warning if [`DeckConfig::to_bytes`] can't store the name as written,
  /// `None` if it fits. Reported to the user rather than rejected, so a
  /// configuration that was already flashed still works.
  pub fn name_warning(&self) -> Option<String> {
    let stored_name = self.stored_name();
    if stored_name == self.name {
      return None;
    }

    Some(format!(
      "name \"{}\" is too long and will be stored as \"{}\" - the info page name \
       field holds {} characters plus a null terminator",
      self.name, stored_name, NAME_MAX_CHARS
    ))
  }

  /// The DeckCtrl ROM: the deck info block, then the partition table.
  pub fn to_bytes(&self) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    // Add magic
    bytes.push(0xBC);
    bytes.push(0xDC);
    bytes.push(self.version_major);
    bytes.push(self.version_minor);
    bytes.push(self.vid);
    bytes.push(self.pid);
    
    // Add revision string length and bytes
    bytes.push(self.rev as u8);
    
    // Add name as fixed size array, zero terminated
    let name_bytes = self.stored_name().as_bytes();
    let mut name_array = [0u8; NAME_FIELD_LEN];
    name_array[..name_bytes.len()].copy_from_slice(name_bytes);
    bytes.extend_from_slice(&name_array);

    if let Some(mfg) = &self.manufactured {
      // Parse date YYYY-MM-DD and encode as 1 byte year (offset from 2000) + 1 byte month + 1 byte day
      let parts: Vec<&str> = mfg.split('-').collect();
      if parts.len() == 3 {
        let year: u16 = parts[0].parse().unwrap_or(0);
        let month: u8 = parts[1].parse().unwrap_or(0);
        let day: u8 = parts[2].parse().unwrap_or(0);
        bytes.push((year - 2000) as u8);
        bytes.push(month);
        bytes.push(day);
      }
    }

    // Zero pad after header
    while bytes.len() < 0x1F {
      bytes.push(0);
    }

    // Calculate checksum: sum of first 0x1F bytes, then write value at 0x1F that makes total sum 0
    let sum: u8 = bytes.iter().take(0x1F).fold(0u8, |acc, &b| acc.wrapping_add(b));
    let checksum = (0u8).wrapping_sub(sum);
    bytes.push(checksum);

    debug_assert_eq!(bytes.len(), INFO_BLOCK_LEN);
    bytes.extend_from_slice(&partition_table(&self.partitions)?);

    Ok(bytes)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace()
      .map(|b| u8::from_str_radix(b, 16).unwrap())
      .collect()
  }

  fn table(yaml: &str) -> Result<Vec<u8>> {
    let partitions: Vec<Partition> = serde_yaml::from_str(yaml)?;
    partition_table(&partitions)
  }

  #[test]
  fn crc32_matches_zlib() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
  }

  #[test]
  fn qcc_1_table_matches_the_spec_example() {
    let bytes = table(
      r#"
- type: PLAT
  platform: QCC-1
  pins:
    - { role: PWR, gpio: 12 }
    - { role: EN, gpio: 2 }
    - { role: BOOT, gpio: 7 }
    - { role: USEL, gpio: 0 }
- type: LINK
  protocol: syslink2
  port: platform
  baud: 1000000
"#,
    )
    .unwrap();
    let expected = hex(
      "2B 00 50 4C 41 54 01 05 51 43 43 2D 31 04 \
       50 57 52 20 0C 00 45 4E 20 20 02 00 42 4F 4F 54 07 00 55 53 45 4C 00 00 \
       00 6E F8 21 09 \
       11 00 4C 49 4E 4B 01 01 00 40 42 0F 00 FC 5D 06 B8 \
       00 00",
    );
    assert_eq!(bytes, expected);
  }

  #[test]
  fn i2c_link_encodes_the_address() {
    let bytes = table(
      r#"
- type: LINK
  protocol: syslink2
  port: i2c
  address: 0x30
"#,
    )
    .unwrap();
    assert_eq!(bytes, hex("0E 00 4C 49 4E 4B 01 01 03 30 B4 D3 19 FC 00 00"));
  }

  #[test]
  fn active_low_sets_flag_bit_0() {
    let bytes = table(
      r#"
- type: PLAT
  platform: X-1
  pins:
    - { role: PWR, gpio: 3, active_low: true }
"#,
    )
    .unwrap();
    // length, type, format, id, pin count, then the pin entry
    assert_eq!(&bytes[12..18], b"PWR \x03\x01");
  }

  #[test]
  fn raw_partition_is_written_as_is() {
    let bytes = table("- { type: raw, code: abcd, data: [1, 2] }").unwrap();
    assert_eq!(&bytes[..8], &hex("0C 00 61 62 63 64 01 02")[..]);
    assert_eq!(bytes.len(), 12 + 2);
  }

  #[test]
  fn empty_table_is_just_the_terminator() {
    assert_eq!(partition_table(&[]).unwrap(), vec![0x00, 0x00]);
  }

  #[test]
  fn rejects_invalid_tables() {
    let invalid = [
      // two platforms
      "- { type: PLAT, platform: A-1, pins: [] }\n- { type: PLAT, platform: B-1, pins: [] }",
      // platform port without a platform
      "- { type: LINK, protocol: syslink2, port: platform, baud: 1000000 }",
      // UART link without baud, I2C link without address
      "- { type: LINK, protocol: syslink2, port: uart1 }",
      "- { type: LINK, protocol: syslink2, port: i2c }",
      // settings for the wrong port
      "- { type: LINK, protocol: syslink2, port: i2c, address: 0x30, baud: 115200 }",
      // DeckCtrl address
      "- { type: LINK, protocol: syslink2, port: i2c, address: 0x44 }",
      // role too long, duplicated role, duplicated GPIO
      "- { type: PLAT, platform: A-1, pins: [{ role: POWER, gpio: 1 }] }",
      "- { type: PLAT, platform: A-1, pins: [{ role: PWR, gpio: 1 }, { role: PWR, gpio: 2 }] }",
      "- { type: PLAT, platform: A-1, pins: [{ role: PWR, gpio: 1 }, { role: EN, gpio: 1 }] }",
      // platform name too long
      "- { type: PLAT, platform: ABCDEFGHIJKLMNOP, pins: [] }",
      // raw code not 4 characters
      "- { type: raw, code: abc, data: [] }",
      // unknown field
      "- { type: LINK, protocol: syslink2, port: i2c, address: 0x30, speed: 400 }",
    ];
    for yaml in invalid {
      assert!(table(yaml).is_err(), "accepted: {}", yaml);
    }
  }

  #[test]
  fn table_must_fit_the_partition_area() {
    let partitions: Vec<Partition> = (0..2)
      .map(|_| Partition::Raw { code: "abcd".into(), data: vec![0; 1000] })
      .collect();
    assert!(partition_table(&partitions).is_err());
  }

  #[test]
  fn rom_starts_the_table_after_the_info_block() {
    let config: DeckConfig = serde_yaml::from_str(
      "version_major: 0\nversion_minor: 1\nvid: 0xBC\npid: 0x20\nrev: 'A'\nname: Deck Ctrl\npartitions: []\n",
    )
    .unwrap();
    let rom = config.to_bytes().unwrap();
    assert_eq!(rom.len(), INFO_BLOCK_LEN + 2);
    assert_eq!(&rom[INFO_BLOCK_LEN..], &[0x00, 0x00]);
  }
}