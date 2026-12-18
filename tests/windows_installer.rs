//! Static checks on the Windows installer definition (no Windows needed).
//!
//! A `<Directory Id="…">` whose Id is a Windows Installer system folder property does not
//! nest where it is written: Windows Installer resolves it to the system folder. A per-user
//! install then tries to write into, for example, `C:\Windows\Fonts` and fails with
//! "Access denied" (#77).

const WXS: &str = include_str!("../packaging/windows/fashioncraft.wxs");

/// Windows Installer system folder properties (the "Folder" properties of the
/// Windows Installer property reference), plus WiX's 32/64-bit standard directories.
const SYSTEM_FOLDERS: &[&str] = &[
    "AdminToolsFolder",
    "AppDataFolder",
    "CommonAppDataFolder",
    "CommonFiles64Folder",
    "CommonFiles6432Folder",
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
    "ProgramFiles6432Folder",
    "ProgramFilesFolder",
    "ProgramMenuFolder",
    "RecentFolder",
    "SendToFolder",
    "StartMenuFolder",
    "StartupFolder",
    "System16Folder",
    "System64Folder",
    "System6432Folder",
    "SystemFolder",
    "TempFolder",
    "TemplateFolder",
    "WindowsFolder",
    "WindowsVolume",
];

/// One `<Directory …>` start tag: its Id (if any) and its byte offset in `text`.
struct DirectoryTag<'a> {
    id: Option<&'a str>,
    at: usize,
    self_closing: bool,
}

/// Every `<Directory …>` start tag of `text`, with its Id read only inside that tag, with
/// either quote and optional spaces around `=`. `<DirectoryRef>` and the like are skipped.
fn directory_tags(text: &str) -> Vec<DirectoryTag<'_>> {
    let mut tags = Vec::new();
    let mut from = 0;
    while let Some(found) = text[from..].find("<Directory") {
        let at = from + found;
        from = at + "<Directory".len();
        let rest = &text[from..];
        if !rest.starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/') {
            continue;
        }
        let tag = &rest[..rest.find('>').unwrap_or(rest.len())];
        tags.push(DirectoryTag {
            id: attribute(tag, "Id"),
            at,
            self_closing: tag.trim_end().ends_with('/'),
        });
    }
    tags
}

/// The value of attribute `name` in the text of one start tag.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(found) = tag[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        if !tag[..at].ends_with(char::is_whitespace) {
            continue;
        }
        let Some(value) = tag[from..].trim_start().strip_prefix('=') else {
            continue;
        };
        let value = value.trim_start();
        let quote = value.chars().next().filter(|q| *q == '"' || *q == '\'')?;
        let value = &value[1..];
        return Some(&value[..value.find(quote)?]);
    }
    None
}

#[test]
fn the_directory_parser_reads_every_spelling() {
    let text = "<Directory Id=\"A\"/> <Directory\n  Name=\"x\" Id='B'> <Directory Id = \"C\">\
                <DirectoryRef Id=\"NotADirectory\"/> <Directory Name=\"noId\"> <Component Id=\"D\"/>";
    let ids: Vec<_> = directory_tags(text).iter().map(|t| t.id).collect();
    assert_eq!(ids, [Some("A"), Some("B"), Some("C"), None]);
}

#[test]
fn no_nested_directory_reuses_a_system_folder_id() {
    let ids: Vec<_> = directory_tags(WXS).iter().filter_map(|t| t.id).collect();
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
fn the_interface_font_is_installed_inside_the_assets_folder() {
    let tags = directory_tags(WXS);
    let find = |id| {
        tags.iter()
            .find(|t| t.id == Some(id))
            .unwrap_or_else(|| panic!("no <Directory Id=\"{id}\">"))
            .at
    };
    let (assets, fonts) = (find("AssetsFolder"), find("AppFontsFolder"));
    assert!(
        assets < fonts,
        "fonts must come after the assets folder opens"
    );
    // Still inside assets: every directory opened in between was closed again.
    let opened = tags
        .iter()
        .filter(|t| t.at > assets && t.at < fonts && !t.self_closing)
        .count();
    let closed = WXS[assets..fonts].matches("</Directory>").count();
    assert_eq!(
        opened, closed,
        "the assets folder closes before the fonts folder"
    );
    let fonts_tag = &WXS[fonts..];
    let end = fonts_tag.find("</Directory>").expect("fonts folder closes");
    assert!(fonts_tag[..end].contains("NotoSansSC-Regular.otf"));
}
