//! Static checks on the Windows installer definition (no Windows needed).
//!
//! A `<Directory Id="…">` whose Id is a Windows Installer system folder property does not
//! nest where it is written: Windows Installer resolves it to the system folder. A per-user
//! install then tries to write into, for example, `C:\Windows\Fonts` and fails with
//! "Access denied" (#77).

const WXS: &str = include_str!("../packaging/windows/fashioncraft.wxs");

/// Windows Installer system folder properties (the "Folder" properties of the
/// Windows Installer property reference).
const SYSTEM_FOLDERS: &[&str] = &[
    "AdminToolsFolder",
    "AppDataFolder",
    "CommonAppDataFolder",
    "CommonFiles64Folder",
    "CommonFilesFolder",
    "DesktopFolder",
    "FavoritesFolder",
    "FontsFolder",
    "LocalAppDataFolder",
    "MyPicturesFolder",
    "NetHoodFolder",
    "PersonalFolder",
    "PrintHoodFolder",
    "ProgramFiles64Folder",
    "ProgramFilesFolder",
    "ProgramMenuFolder",
    "RecentFolder",
    "SendToFolder",
    "StartMenuFolder",
    "StartupFolder",
    "System16Folder",
    "System64Folder",
    "SystemFolder",
    "TempFolder",
    "TemplateFolder",
    "WindowsFolder",
    "WindowsVolume",
];

fn directory_ids() -> Vec<&'static str> {
    WXS.split("<Directory ")
        .skip(1)
        .filter_map(|tag| {
            let rest = &tag[tag.find("Id=\"")? + 4..];
            Some(&rest[..rest.find('"')?])
        })
        .collect()
}

#[test]
fn no_nested_directory_reuses_a_system_folder_id() {
    let ids = directory_ids();
    assert!(
        ids.contains(&"INSTALLFOLDER"),
        "parsed no directories: {ids:?}"
    );
    let reserved: Vec<_> = ids
        .iter()
        .filter(|id| SYSTEM_FOLDERS.contains(id))
        .collect();
    assert!(
        reserved.is_empty(),
        "these <Directory> Ids are Windows Installer system folders and would not nest \
         inside the install folder (use <StandardDirectory> for a system folder): {reserved:?}"
    );
}

#[test]
fn the_interface_font_is_installed_beside_the_app() {
    let fonts = WXS
        .find("<Directory Id=\"AppFontsFolder\" Name=\"fonts\">")
        .expect("the fonts folder of the app");
    let assets = WXS
        .find("<Directory Id=\"AssetsFolder\" Name=\"assets\">")
        .expect("the assets folder");
    assert!(assets < fonts, "fonts must sit under assets");
    assert!(WXS[fonts..].contains("NotoSansSC-Regular.otf"));
}
