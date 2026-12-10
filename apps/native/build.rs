//! Embeds the Windows resources into the executable: the app icon and the version information (product, company,
//! description and version) that Windows and antivirus tools read from it. Other systems skip it.

use std::path::PathBuf;

const RESOURCE_FILE: &str = "native.rc";
const ICON_FILE: &str = "resources/icon.ico";
const PRODUCT_NAME: &str = "CuciCode Native";
const COMPANY_NAME: &str = "CuciCode";
const ORIGINAL_FILE_NAME: &str = "cucicode-native.exe";

fn numeric_version(version: &str) -> String {
    let mut parts: Vec<u32> = version.split(['.', '-', '+']).take(3).map(|part| part.parse().unwrap_or(0)).collect();
    parts.resize(4, 0);
    parts.iter().map(u32::to_string).collect::<Vec<_>>().join(",")
}

fn resource_script(icon: &str, version: &str, description: &str) -> String {
    let numeric = numeric_version(version);
    format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "{COMPANY_NAME}"
      VALUE "FileDescription", "{description}"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "cucicode-native"
      VALUE "OriginalFilename", "{ORIGINAL_FILE_NAME}"
      VALUE "ProductName", "{PRODUCT_NAME}"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    )
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed={ICON_FILE}");
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
    let out_dir = PathBuf::from(std::env::var("OUT_DIR")?);
    let icon = manifest_dir.join(ICON_FILE).to_string_lossy().replace('\\', "/");
    let version = std::env::var("CARGO_PKG_VERSION")?;
    let description = std::env::var("CARGO_PKG_DESCRIPTION").ok().filter(|text| !text.is_empty()).unwrap_or_else(|| PRODUCT_NAME.to_owned());
    let script = out_dir.join(RESOURCE_FILE);
    std::fs::write(&script, resource_script(&icon, &version, &description.replace('"', "'")))?;
    embed_resource::compile(&script, embed_resource::NONE).manifest_required()?;
    Ok(())
}
