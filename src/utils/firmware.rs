use anyhow::{bail, Result};
use std::collections::HashMap;
use serde::{Deserialize, Serialize, Deserializer};

fn string_or_vec<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    use serde::de::{self, Visitor};
    use std::fmt;

    struct StringOrVec;

    impl<'de> Visitor<'de> for StringOrVec {
        type Value = Vec<String>;

        fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
            formatter.write_str("a string or a list of strings")
        }

        fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
        where
            E: de::Error,
        {
            Ok(vec![value.to_owned()])
        }

        fn visit_seq<A>(self, seq: A) -> Result<Self::Value, A::Error>
        where
            A: de::SeqAccess<'de>,
        {
            Deserialize::deserialize(de::value::SeqAccessDeserializer::new(seq))
        }
    }

    deserializer.deserialize_any(StringOrVec)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct FileInfo {
  platform: String,
  #[serde(deserialize_with = "string_or_vec")]
  target: Vec<String>,
  #[serde(rename = "type")]
  file_type: String,
  release: String,
  repository: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  requires: Option<Vec<String>>,
  #[serde(skip_serializing_if = "Option::is_none")]
  provides: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Manifest {
  version: u32,
  subversion: u32,
  fw_platform: String,
  release: String,
  files: HashMap<String, FileInfo>,
}

/// Manifest `type` of the combined nRF51 bootloader and softdevice binary.
pub const NRF51_SOFTDEVICE_TYPE: &str = "bootloader+softdevice";

/// Version of a binary given with --bin, which has no manifest to name one.
const BIN_VERSION: &str = "custom";

#[derive(Debug, Clone)]
pub enum FlashStartOverride {
    Address(u32),
    Page(u16),
}

#[derive(Clone)]
pub struct Firmware {
    pub data: Vec<u8>,
    pub file_name: String,
    pub target: String,
    pub version: String,
    pub file_type: String,
    pub start_override: Option<FlashStartOverride>,
    /// Softdevice this binary needs to already be on the device, from the
    /// manifest's `requires` (e.g. `sd-s130` for the nRF51 firmware).
    pub requires: Vec<String>,
    /// Softdevice this binary brings with it, from the manifest's `provides`
    /// (set on the `bootloader+softdevice` bundle).
    pub provides: Vec<String>,
}

impl std::fmt::Debug for Firmware {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("Firmware")
      .field("file_name", &self.file_name)
      .field("target", &self.target)
      .field("version", &self.version)
      .field("file_type", &self.file_type)
      .field("start_override", &self.start_override)
      .field("data_size", &self.data.len())
      .finish()
  }
}

struct FirmwareArchive {
    manifest: Manifest,
    binaries: HashMap<String, Firmware>,
}

impl FirmwareArchive {

    fn manifest_from_bytes(data: &[u8]) -> Result<Manifest, anyhow::Error> {
        let manifest: Manifest = serde_json::from_slice(data)?;
        Ok(manifest)
    }

    pub fn from_zip(data: Vec<u8>) -> Result<Self, anyhow::Error> {
        // Extract binaries from zip_data
        let cursor = std::io::Cursor::new(data);
        let mut archive = zip::ZipArchive::new(cursor)?;

        let mut extracted_bins = HashMap::new();

        let mut manifest_file = archive.by_name("manifest.json")?;
        let mut manifest_data = Vec::new();
        std::io::Read::read_to_end(&mut manifest_file, &mut manifest_data)?;
        drop(manifest_file);

        let manifest = Self::manifest_from_bytes(&manifest_data)?;

        if manifest.version != 2 || manifest.subversion != 1 {
            bail!("Unsupported manifest version: {}.{}", manifest.version, manifest.subversion);
        }

        for i in 0..archive.len() {
          let mut file = archive.by_index(i)?;
          let name = file.name()?.into_owned();
          if file.is_file() && name != "manifest.json" {
            let mut buffer = Vec::new();
            std::io::Read::read_to_end(&mut file, &mut buffer)?;
            
            let file_info = manifest.files.get(&name).ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("File {} not found in manifest", name),
                )
            })?;

            for target in &file_info.target {
              let target_and_type = format!("{}-{}", target, file_info.file_type);

              extracted_bins.insert(target_and_type, Firmware {
                  data: buffer.clone(),
                  file_name: name.clone(),
                  target: target.to_string(),
                  version: file_info.release.to_string(),
                  file_type: file_info.file_type.to_string(),
                  start_override: None,
                  requires: file_info.requires.clone().unwrap_or_default(),
                  provides: file_info.provides.clone().unwrap_or_default(),
              });
            }
          }
        }

        Ok(FirmwareArchive {
            manifest: manifest,
            binaries: extracted_bins,
        })
    }
}

async fn download_release_zip(release: &String, platform_release: &String) -> Result<Vec<u8>, anyhow::Error> {
    // Placeholder for downloading and extracting firmware binaries from a release zip

    let release_name = format!("firmware-{}-{}.zip", platform_release, release);
    println!("Downloading release: {}", release_name);

    let octocrab = octocrab::Octocrab::builder().build()?;
    let release_obj = octocrab
      .repos("bitcraze", "crazyflie-release")
      .releases()
      .get_by_tag(&release)
      .await?;

    // Find the zip asset
    let asset = release_obj
      .assets
      .iter()
      .find(|a| a.name == release_name)
      .ok_or_else(|| {
        std::io::Error::new(
          std::io::ErrorKind::NotFound,
          format!("Asset {} not found in release", release_name),
        )
      })?;

    // Download the asset
    let response = reqwest::get(asset.browser_download_url.clone()).await?;
    let zip_data = response.bytes().await?.to_vec();

    Ok(zip_data)
}

/// The firmware platform of a Crazyflie, from the platform it reports (its
/// device type name, like "Crazyflie 2.1"): the `PLATFORM` its firmware is
/// built for, also the name of its release files. The Crazyflie 2.0 and 2.1
/// are one firmware platform, `cf2`, and take the same STM32 and nRF51
/// images.
pub fn firmware_platform(platform: &str) -> Result<&'static str, anyhow::Error> {
    match platform {
        "Crazyflie Bolt 1.1" => Ok("bolt"),
        "Crazyflie 2.0" | "Crazyflie 2.1" => Ok("cf2"),
        "Crazyflie 2.1 Brushless" => Ok("cf21bl"),
        "Flapper (Bolt 1.1)" => Ok("flapper"),
        "Roadrunner 1.0" => Ok("tag"),
        _ => bail!("Unknown platform: {}", platform),
    }
}

#[derive(Clone)]
pub struct FirmwareUpgrade {
    bins: HashMap<String, Firmware>,
}

impl FirmwareUpgrade {

    pub fn get_target_and_types(&self) -> Vec<String> {
        self.bins.keys().cloned().collect()
    }

    // pub fn get_firmware_for_target(&self, target: &String) -> Option<&Firmware> {
    //     self.bins.get(target)
    // }

    /// Firmware for the MCUs, excluding the nRF51 bootloader+softdevice
    /// bundle — that one is flashed separately by [`nrf51_softdevice`],
    /// to a different place in flash and only when it's actually needed.
    pub fn get_firmware_for_bootloader(&self) -> Vec<Firmware> {
        self.bins
            .values()
            .filter(|fw| fw.target == "stm32" || fw.target == "nrf51")
            .filter(|fw| fw.file_type != NRF51_SOFTDEVICE_TYPE)
            .cloned()
            .collect()
    }

    /// The nRF51 bootloader+softdevice bundle from the archive, if it has one.
    pub fn nrf51_softdevice(&self) -> Option<Firmware> {
        self.bins
            .values()
            .find(|fw| fw.target == "nrf51" && fw.file_type == NRF51_SOFTDEVICE_TYPE)
            .cloned()
    }

    /// The nRF51 bootloader+softdevice bundle if it is a file given with
    /// --bin, rather than a released one from a release or zip.
    pub fn nrf51_softdevice_from_bin(&self) -> Option<Firmware> {
        self.nrf51_softdevice().filter(|fw| fw.version == BIN_VERSION)
    }

    /// The softdevice the nRF51 firmware in this archive needs, from its
    /// `requires`. Errors if the archive asks for two different ones, which
    /// would mean we can't satisfy both.
    pub fn required_nrf51_softdevice(&self) -> Result<Option<String>, anyhow::Error> {
        let mut required: Option<String> = None;

        for fw in self.bins.values().filter(|fw| fw.target == "nrf51") {
            for requirement in &fw.requires {
                match &required {
                    None => required = Some(requirement.clone()),
                    Some(existing) if existing != requirement => bail!(
                        "Cannot flash nRF51, conflicting softdevice requirements: {} and {}",
                        existing,
                        requirement
                    ),
                    Some(_) => {}
                }
            }
        }

        Ok(required)
    }

    pub fn get_firmware_for_deckctrl(&self) -> Vec<Firmware> {
        self.bins
            .values()
            .filter(|fw| fw.target == "deckctrl")
            .cloned()
            .collect()
    }

    pub fn get_firmware_for_decks(&self) -> Vec<Firmware> {
        self.bins
            .values()
            .filter(|fw| fw.target != "stm32" && fw.target != "nrf51" && fw.target != "deckctrl")
            .cloned()
            .collect()
    }

    pub fn filter_targets(&mut self, selected: &Vec<String>) {
        self.bins.retain(|key, _| selected.contains(key));
    }

    /// The firmware for a firmware platform (see [`firmware_platform`]).
    pub async fn new(firmware_platform: &str, release: &Option<String>, zip: &Option<String>, bin: &Option<HashMap<String, String>>) -> Result<Self, anyhow::Error> {

        let platform_release = firmware_platform.to_string();

        let mut bins = match (release, zip) {
          (Some(release), None) => {
              // Download release zip and extract binaries
              let zip_data = download_release_zip(&release, &platform_release).await?;
              let archive = FirmwareArchive::from_zip(zip_data)?;

              if archive.manifest.fw_platform != *platform_release {
                  bail!("Release platform {} does not match connected platform {}", archive.manifest.fw_platform, platform_release);
              }

              archive.binaries
          },
          (None, Some(zip_path)) => {
              // Read zip file from path and extract binaries
              let zip_data = std::fs::read(zip_path)?;
              let archive = FirmwareArchive::from_zip(zip_data)?;

              if archive.manifest.fw_platform != *platform_release {
                  bail!("Release platform {} does not match connected platform {}", archive.manifest.fw_platform, platform_release);
              }
              archive.binaries
          },
          _ => {
              HashMap::new()
          }
        };

        // Overload with the supplied binaries if any
        // dbg!(&bin);
        if let Some(bin_map) = bin {
            for (key, path) in bin_map {
                let data = std::fs::read(path)?;

                // Parse optional @address or @page from the key
                // Format: target-type@0xADDRESS or target-type@PAGE
                let (target_type_key, start_override) = if let Some((base, override_str)) = key.split_once('@') {
                    let start_override = if let Some(hex_str) = override_str.strip_prefix("0x").or_else(|| override_str.strip_prefix("0X")) {
                        let addr = u32::from_str_radix(hex_str, 16)
                            .map_err(|_| anyhow::anyhow!("Invalid hex address in '{}': '{}'", key, override_str))?;
                        Some(FlashStartOverride::Address(addr))
                    } else {
                        let page = override_str.parse::<u16>()
                            .map_err(|_| anyhow::anyhow!("Invalid page number in '{}': '{}' (use 0x prefix for addresses)", key, override_str))?;
                        Some(FlashStartOverride::Page(page))
                    };
                    (base.to_string(), start_override)
                } else {
                    (key.clone(), None)
                };

                let parts: Vec<&str> = target_type_key.split('-').collect();
                let target = parts.get(0).unwrap().to_string();
                let file_type = parts.get(1).unwrap_or(&"fw").to_string();
                bins.insert(target_type_key.clone(), Firmware {
                    data,
                    file_name: path.clone(),
                    target,
                    version: BIN_VERSION.to_string(),
                    file_type,
                    start_override,
                    // A raw --bin has no manifest, so nothing is declared. A
                    // bundle supplied this way is taken at face value.
                    requires: Vec::new(),
                    provides: Vec::new(),
                });
            }
        }

        // dbg!(&bins);

        Ok(FirmwareUpgrade {
            bins
        })
    }
}

async fn get_releases() -> Result<Vec<octocrab::models::repos::Release>, anyhow::Error> {
    let octocrab = octocrab::Octocrab::builder().build()?;
    let releases = octocrab
        .repos("bitcraze", "crazyflie-release")
        .releases()
        .list()
        .per_page(10)
        .send()
        .await?;

    Ok(releases.items)
}

pub async fn get_release_labels() -> Result<Vec<String>, anyhow::Error> {
    let releases = get_releases().await?;
    let labels = releases
        .iter()
        .filter_map(|r| r.name.clone())
        .collect::<Vec<String>>();

    Ok(labels)
}

pub async fn print_releases() -> Result<(), anyhow::Error> {
    let releases = get_releases().await?;

    println!("Latest Crazyflie firmware releases:");
    for release in releases {
        println!(
            "- {}\t{}",
            release.name.unwrap_or_else(|| "Unnamed release".to_string()),
            release.published_at.map(|dt| dt.to_string()).unwrap_or_else(|| "Unknown date".to_string())
        );
    }

    Ok(())
}

#[cfg(test)]
impl FirmwareUpgrade {
    /// An upgrade of these binaries, keyed by target and type as `new` does.
    pub(crate) fn from_binaries(binaries: Vec<Firmware>) -> Self {
        let bins = binaries
            .into_iter()
            .map(|fw| (format!("{}-{}", fw.target, fw.file_type), fw))
            .collect();
        FirmwareUpgrade { bins }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A binary for `target`-`file_type`, as --bin gives one, or from a
    /// release when `version` is set.
    pub(crate) fn binary(target: &str, file_type: &str, version: Option<&str>) -> Firmware {
        Firmware {
            data: vec![0xFF; 4],
            file_name: format!("{}-{}.bin", target, file_type),
            target: target.to_string(),
            version: version.unwrap_or(BIN_VERSION).to_string(),
            file_type: file_type.to_string(),
            start_override: None,
            requires: Vec::new(),
            provides: Vec::new(),
        }
    }

    #[test]
    fn crazyflie_2_0_and_2_1_are_the_cf2_firmware_platform() {
        assert_eq!(firmware_platform("Crazyflie 2.0").unwrap(), "cf2");
        assert_eq!(firmware_platform("Crazyflie 2.1").unwrap(), "cf2");
    }

    #[test]
    fn nrf51_bootloader_from_bin_is_found() {
        let upgrade = FirmwareUpgrade::from_binaries(vec![binary("nrf51", NRF51_SOFTDEVICE_TYPE, None)]);
        assert!(upgrade.nrf51_softdevice_from_bin().is_some());
    }

    #[test]
    fn released_nrf51_bootloader_is_not_from_bin() {
        let upgrade = FirmwareUpgrade::from_binaries(vec![
            binary("nrf51", NRF51_SOFTDEVICE_TYPE, Some("2026.08")),
            binary("nrf51", "fw", None),
        ]);
        assert!(upgrade.nrf51_softdevice().is_some());
        assert!(upgrade.nrf51_softdevice_from_bin().is_none());
    }
}
