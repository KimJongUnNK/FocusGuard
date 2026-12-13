//! Echte Windows-App: Die heruntergeladene exe installiert sich beim ersten Start selbst nach
//! `C:\Programme\Focus Guard`, legt Startmenü- und Desktop-Verknüpfung an und trägt sich unter
//! „Apps & Features“ ein (dort auch deinstallierbar). Danach läuft immer die installierte Kopie.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

pub const APP_NAME: &str = "Focus Guard";
pub const EXE_NAME: &str = "FocusGuard.exe";
/// Schlüssel unter HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\FocusGuard";

/// Was beim Start passieren soll.
#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    /// Läuft schon aus dem Installationsordner (oder portabel gewünscht).
    RunHere,
    /// Installierte Version ist gleich neu oder neuer: die starten.
    LaunchInstalled,
    /// Nicht oder älter installiert: diese exe hinkopieren, dann starten.
    InstallThenLaunch,
}

fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    norm(a) == norm(b)
}

/// Entscheidung, rein aus Pfaden und Versionen (testbar).
pub fn plan(
    current_exe: &Path,
    target: &Path,
    target_exists: bool,
    installed_version: Option<&str>,
    mine: &str,
) -> Plan {
    if same_path(current_exe, target) {
        return Plan::RunHere;
    }
    if !target_exists {
        return Plan::InstallThenLaunch;
    }
    match installed_version {
        Some(v) if !crate::update::is_newer(mine, v) => Plan::LaunchInstalled,
        _ => Plan::InstallThenLaunch,
    }
}

/// exe an ihren Platz bringen. Läuft dort gerade eine alte Version, wird sie wie beim Update
/// umbenannt (Windows erlaubt das bei laufenden exe-Dateien) und beim nächsten Start aufgeräumt.
pub fn place(data: &[u8], target: &Path) -> Result<()> {
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("{} nicht anlegbar", dir.display()))?;
    }
    if !target.exists() {
        let tmp = target.with_file_name("FocusGuard.new.exe");
        std::fs::write(&tmp, data)
            .with_context(|| format!("{} nicht schreibbar", tmp.display()))?;
        std::fs::rename(&tmp, target).context("exe nicht an ihren Platz verschiebbar")?;
        return Ok(());
    }
    crate::update::swap_in(
        target,
        &target.with_file_name("FocusGuard.new.exe"),
        data,
        data.len() as u64,
    )
}

/// Läuft gerade eine Fokus-Session? Dann wird nicht deinstalliert (sonst wäre das ein Notausgang ohne Hürde).
pub fn session_running(data_dir: &Path, now: f64) -> bool {
    std::fs::read(data_dir.join("session.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<crate::session::State>(&b).ok())
        .is_some_and(|s| s.end > now)
}

/// Name der Aufgabe (Windows-Aufgabenplanung) bzw. des Startdienstes (Mac)
pub const AUTOSTART_TASK: &str = "Focus Guard";
/// Windows: Aufgabe "mit Admin-Rechten starten, ohne Nachfrage". Die exe selbst fordert keine Admin-Rechte mehr an
/// (sonst fragte Windows bei jedem Klick "Ja?"); ein normaler Start ruft diese Aufgabe auf.
pub const START_TASK: &str = "Focus Guard Start";
pub const AUTOSTART_AGENT: &str = "de.focusguard.autostart";

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Windows: Aufgabe "beim Anmelden starten", mit höchsten Rechten (keine UAC-Abfrage), auch im Akkubetrieb.
/// Ein Run-Eintrag in der Registry ginge nicht: Windows überspringt Apps, die Admin-Rechte verlangen.
pub fn task_xml(exe: &str, user: &str) -> String {
    task_xml_for(exe, user, true)
}

/// `logon`: beim Anmelden still starten (Autostart). Sonst: nur auf Abruf, für den normalen Start per Klick
/// (mehrere Aufrufe parallel erlaubt: eine zweite Instanz holt dann das offene Fenster nach vorne).
pub fn task_xml_for(exe: &str, user: &str, logon: bool) -> String {
    let (desc, triggers, multi, args) = if logon {
        (
            "Focus Guard beim Anmelden starten (still im Tray)",
            format!("<Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{}</UserId><Delay>PT10S</Delay></LogonTrigger></Triggers>", xml_escape(user)),
            "IgnoreNew",
            "<Arguments>--autostart</Arguments>",
        )
    } else {
        (
            "Focus Guard ohne Admin-Nachfrage starten",
            "<Triggers/>".to_string(),
            "Parallel",
            "",
        )
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>{desc}</Description></RegistrationInfo>
  {triggers}
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>{multi}</MultipleInstancesPolicy>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command>{args}</Exec></Actions>
</Task>
"#,
        exe = xml_escape(exe),
        user = xml_escape(user)
    )
}

/// Mac: Startdienst, der beim Anmelden die App öffnet (still in der Menüleiste).
pub fn launch_agent_plist(bundle: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>{AUTOSTART_AGENT}</string>
  <key>ProgramArguments</key><array><string>/usr/bin/open</string><string>-g</string><string>-a</string><string>{bundle}</string><string>--args</string><string>--autostart</string></array>
  <key>RunAtLoad</key><true/>
</dict></plist>
"#,
        bundle = xml_escape(bundle)
    )
}

/// Autostart an/aus. Windows: nur für die installierte Kopie; Mac: nur aus einer .app heraus.
pub fn set_autostart(on: bool) -> Result<()> {
    #[cfg(windows)]
    {
        win::set_autostart(on)
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .context("HOME unbekannt")?;
        let plist = home
            .join("Library/LaunchAgents")
            .join(format!("{AUTOSTART_AGENT}.plist"));
        let bundle = std::env::current_exe()
            .ok()
            .and_then(|e| crate::update::bundle_of(&e));
        match (on, bundle) {
            (true, Some(b)) => {
                std::fs::create_dir_all(plist.parent().unwrap_or(&home))?;
                let text = launch_agent_plist(&b.to_string_lossy());
                if std::fs::read_to_string(&plist).ok().as_deref() != Some(text.as_str()) {
                    std::fs::write(&plist, text)?;
                }
                Ok(())
            }
            (true, None) => Ok(()), // nicht als App gestartet (Entwicklung): nichts eintragen
            (false, _) => {
                let _ = std::fs::remove_file(&plist);
                Ok(())
            }
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = on;
        Ok(())
    }
}

#[cfg(windows)]
pub use win::{
    ensure_registered, install_dir, install_self, installed_exe, installed_version,
    launch_via_task, uninstall_files,
};

#[cfg(windows)]
mod win {
    use super::*;
    use windows::core::{Interface, HSTRING, PCWSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegGetValueW, RegSetValueExW, HKEY,
        HKEY_LOCAL_MACHINE, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
    };
    use windows::Win32::UI::Shell::{
        FOLDERID_CommonPrograms, FOLDERID_ProgramFiles, FOLDERID_PublicDesktop, IShellLinkW,
        SHGetKnownFolderPath, ShellLink, KF_FLAG_DEFAULT,
    };

    fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
        unsafe {
            let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            s.map(PathBuf::from)
        }
    }

    /// C:\Program Files\Focus Guard (deutsch angezeigt als „Programme“).
    pub fn install_dir() -> PathBuf {
        known_folder(&FOLDERID_ProgramFiles)
            .or_else(|| std::env::var_os("ProgramW6432").map(PathBuf::from))
            .or_else(|| std::env::var_os("ProgramFiles").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
            .join(APP_NAME)
    }

    pub fn installed_exe() -> PathBuf {
        install_dir().join(EXE_NAME)
    }

    fn shortcut_paths() -> Vec<PathBuf> {
        [&FOLDERID_CommonPrograms, &FOLDERID_PublicDesktop]
            .into_iter()
            .filter_map(known_folder)
            .map(|d| d.join(format!("{APP_NAME}.lnk")))
            .collect()
    }

    fn create_shortcut(lnk: &Path, target: &Path) -> Result<()> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(target.as_os_str()))?;
            if let Some(dir) = target.parent() {
                link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
            }
            link.SetIconLocation(&HSTRING::from(target.as_os_str()), 0)?;
            link.SetDescription(&HSTRING::from("Handy weg, Seiten zu, lernen."))?;
            let file: IPersistFile = link.cast()?;
            if let Some(dir) = lnk.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            file.Save(&HSTRING::from(lnk.as_os_str()), true)?;
        }
        Ok(())
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn set_str(key: HKEY, name: &str, value: &str) -> Result<()> {
        let data = wide(value);
        let bytes =
            unsafe { std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2) };
        unsafe { RegSetValueExW(key, &HSTRING::from(name), None, REG_SZ, Some(bytes)) }
            .ok()
            .context(format!("Registry: {name}"))
    }

    fn set_dword(key: HKEY, name: &str, value: u32) -> Result<()> {
        unsafe {
            RegSetValueExW(
                key,
                &HSTRING::from(name),
                None,
                REG_DWORD,
                Some(&value.to_le_bytes()),
            )
        }
        .ok()
        .context(format!("Registry: {name}"))
    }

    /// Eintrag unter „Apps & Features“ (Einstellungen → Apps), inkl. Deinstallieren-Knopf.
    fn register(exe: &Path) -> Result<()> {
        let dir = exe.parent().unwrap_or(exe);
        let size_kb = std::fs::metadata(exe)
            .map(|m| (m.len() / 1024) as u32)
            .unwrap_or(0);
        let mut key = HKEY::default();
        unsafe {
            RegCreateKeyExW(
                HKEY_LOCAL_MACHINE,
                &HSTRING::from(UNINSTALL_KEY),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                None,
                &mut key,
                None,
            )
            .ok()
            .context("Registry nicht beschreibbar")?;
        }
        let exe_s = exe.display().to_string();
        let r = (|| {
            set_str(key, "DisplayName", APP_NAME)?;
            set_str(key, "DisplayVersion", env!("CARGO_PKG_VERSION"))?;
            set_str(key, "Publisher", "Geek")?;
            set_str(key, "DisplayIcon", &format!("{exe_s},0"))?;
            set_str(key, "InstallLocation", &dir.display().to_string())?;
            set_str(key, "UninstallString", &format!("\"{exe_s}\" --uninstall"))?;
            set_str(
                key,
                "QuietUninstallString",
                &format!("\"{exe_s}\" --uninstall --quiet"),
            )?;
            set_str(
                key,
                "URLInfoAbout",
                &format!("https://github.com/{}", crate::update::REPO),
            )?;
            set_dword(key, "EstimatedSize", size_kb)?;
            set_dword(key, "NoModify", 1)?;
            set_dword(key, "NoRepair", 1)
        })();
        unsafe {
            let _ = RegCloseKey(key);
        }
        r
    }

    /// Version laut „Apps & Features“-Eintrag.
    pub fn installed_version() -> Option<String> {
        let mut buf = [0u16; 64];
        let mut len = (buf.len() * 2) as u32;
        unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                &HSTRING::from(UNINSTALL_KEY),
                &HSTRING::from("DisplayVersion"),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr() as *mut _),
                Some(&mut len),
            )
            .ok()
            .ok()?;
        }
        let n = (len as usize / 2).saturating_sub(1);
        Some(String::from_utf16_lossy(&buf[..n]))
    }

    /// Aufgabe "beim Anmelden starten" anlegen bzw. entfernen (schtasks, XML in UTF-16 mit BOM).
    pub fn set_autostart(on: bool) -> Result<()> {
        if !on {
            let _ = crate::platform::quiet("schtasks")
                .args(["/Delete", "/TN", AUTOSTART_TASK, "/F"])
                .output();
            return Ok(());
        }
        let exe = installed_exe();
        if !exe.exists() {
            return Ok(()); // portabel gestartet: kein Autostart
        }
        let user = match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
            (Ok(d), Ok(u)) => format!("{d}\\{u}"),
            (_, Ok(u)) => u,
            _ => anyhow::bail!("Benutzername unbekannt"),
        };
        let xml = task_xml(&exe.to_string_lossy(), &user);
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(xml.encode_utf16().flat_map(|c| c.to_le_bytes()));
        let path = std::env::temp_dir().join("focusguard-autostart.xml");
        std::fs::write(&path, bytes)?;
        let out = crate::platform::quiet("schtasks")
            .args(["/Create", "/F", "/TN", AUTOSTART_TASK, "/XML"])
            .arg(&path)
            .output()
            .context("schtasks nicht startbar")?;
        let _ = std::fs::remove_file(&path);
        if !out.status.success() {
            anyhow::bail!(
                "Autostart nicht eingerichtet: {}",
                String::from_utf8_lossy(&out.stdout).trim()
            );
        }
        Ok(())
    }

    /// Verknüpfungen + Eintrag anlegen bzw. auffrischen (nach Updates stimmt so auch die Version).
    pub fn ensure_registered(exe: &Path) -> Result<()> {
        for lnk in shortcut_paths() {
            create_shortcut(&lnk, exe).with_context(|| format!("Verknüpfung {}", lnk.display()))?;
        }
        let _ = create_task(
            START_TASK,
            &task_xml_for(&exe.to_string_lossy(), &current_user()?, false),
        );
        register(exe)
    }

    fn current_user() -> Result<String> {
        Ok(
            match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
                (Ok(d), Ok(u)) => format!("{d}\\{u}"),
                (_, Ok(u)) => u,
                _ => anyhow::bail!("Benutzername unbekannt"),
            },
        )
    }

    /// Aufgabe aus XML anlegen (UTF-16 mit BOM, wie schtasks es will).
    fn create_task(name: &str, xml: &str) -> Result<()> {
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(xml.encode_utf16().flat_map(|c| c.to_le_bytes()));
        let path = std::env::temp_dir().join(format!("focusguard-{}.xml", name.replace(' ', "-")));
        std::fs::write(&path, bytes)?;
        let out = crate::platform::quiet("schtasks")
            .args(["/Create", "/F", "/TN", name, "/XML"])
            .arg(&path)
            .output();
        let _ = std::fs::remove_file(&path);
        let out = out.context("schtasks nicht startbar")?;
        if !out.status.success() {
            anyhow::bail!(
                "Aufgabe {name} nicht angelegt: {}",
                String::from_utf8_lossy(&out.stdout).trim()
            );
        }
        Ok(())
    }

    /// Normaler Start ohne Admin-Rechte: über die Aufgabe mit Admin-Rechten starten (keine Nachfrage).
    /// Nur, wenn diese exe die installierte ist (sonst würde eine andere Version starten).
    pub fn launch_via_task() -> bool {
        let Ok(me) = std::env::current_exe() else {
            return false;
        };
        if !same_path(&me, &installed_exe()) {
            return false;
        }
        crate::platform::quiet("schtasks")
            .args(["/Run", "/TN", START_TASK])
            .output()
            .is_ok_and(|o| o.status.success())
    }

    /// Diese exe installieren. Gibt den Pfad der installierten exe zurück.
    pub fn install_self() -> Result<PathBuf> {
        let me = std::env::current_exe().context("Pfad der exe unbekannt")?;
        let target = installed_exe();
        if !same_path(&me, &target) {
            let data = std::fs::read(&me).context("eigene exe nicht lesbar")?;
            place(&data, &target)?;
        }
        ensure_registered(&target)?;
        Ok(target)
    }

    /// Alles entfernen, was die Installation angelegt hat. Der Ordner selbst wird gelöscht,
    /// sobald dieser Prozess beendet ist (eine laufende exe kann sich nicht selbst löschen).
    pub fn uninstall_files() -> Vec<String> {
        let mut errors = Vec::new();
        let _ = set_autostart(false);
        let _ = crate::platform::quiet("schtasks")
            .args(["/Delete", "/TN", START_TASK, "/F"])
            .output();
        crate::clock::restore();
        crate::browser_lock::unlock();
        for lnk in shortcut_paths() {
            if lnk.exists() {
                if let Err(e) = std::fs::remove_file(&lnk) {
                    errors.push(format!("{}: {e}", lnk.display()));
                }
            }
        }
        unsafe {
            let r = RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(UNINSTALL_KEY));
            if r.is_err() && r.0 != 2 {
                errors.push(format!("Registry: Fehler {}", r.0));
            }
        }
        let dir = install_dir();
        if dir.exists() {
            let temp = std::env::temp_dir();
            // Alles außer der laufenden exe sofort löschen
            if let Ok(rd) = std::fs::read_dir(&dir) {
                for e in rd.flatten() {
                    let _ = std::fs::remove_file(e.path());
                }
            }
            // Die laufende exe kurz nach Prozessende per cmd löschen. raw_arg: Rust würde die
            // Anführungszeichen sonst als \" maskieren, das versteht cmd nicht.
            use std::os::windows::process::CommandExt;
            let cmd = format!(
                "/c ping -n 3 127.0.0.1 >nul & rmdir /s /q \"{}\"",
                dir.display()
            );
            if let Err(e) = crate::platform::quiet("cmd")
                .raw_arg(&cmd)
                .current_dir(temp)
                .spawn()
            {
                errors.push(format!("{}: {e}", dir.display()));
            }
            // Falls cmd das nicht schafft: spätestens beim nächsten Neustart weg
            unsafe {
                use windows::Win32::Storage::FileSystem::{
                    MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT,
                };
                let _ = MoveFileExW(
                    &HSTRING::from(dir.join(EXE_NAME).as_os_str()),
                    PCWSTR::null(),
                    MOVEFILE_DELAY_UNTIL_REBOOT,
                );
                let _ = MoveFileExW(
                    &HSTRING::from(dir.as_os_str()),
                    PCWSTR::null(),
                    MOVEFILE_DELAY_UNTIL_REBOOT,
                );
            }
        }
        errors
    }
}

#[cfg(not(windows))]
mod fallback {
    use super::*;
    pub fn install_self() -> Result<PathBuf> {
        anyhow::bail!("Installation gibt es nur unter Windows")
    }
    /// Mac: Admin-Helfer + sudoers-Regel entfernen. Die App selbst kommt in den Papierkorb (macht die Oberfläche).
    pub fn uninstall_files() -> Vec<String> {
        let _ = set_autostart(false);
        #[cfg(target_os = "macos")]
        if let Err(e) = crate::macos::remove_helper() {
            return vec![e];
        }
        Vec::new()
    }
}
#[cfg(not(windows))]
pub use fallback::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_decides_install_launch_or_run() {
        let target = Path::new(r"C:\Program Files\Focus Guard\FocusGuard.exe");
        let dl = Path::new(r"C:\Users\x\Downloads\FocusGuard.exe");
        assert_eq!(
            plan(
                Path::new(r"c:\program files\focus guard\focusguard.exe"),
                target,
                true,
                Some("2.4.0"),
                "2.4.0"
            ),
            Plan::RunHere
        );
        assert_eq!(
            plan(dl, target, false, None, "2.4.0"),
            Plan::InstallThenLaunch
        );
        assert_eq!(
            plan(dl, target, true, Some("2.3.1"), "2.4.0"),
            Plan::InstallThenLaunch
        );
        assert_eq!(
            plan(dl, target, true, Some("2.4.0"), "2.4.0"),
            Plan::LaunchInstalled
        );
        assert_eq!(
            plan(dl, target, true, Some("2.5.0"), "2.4.0"),
            Plan::LaunchInstalled
        );
        assert_eq!(
            plan(dl, target, true, None, "2.4.0"),
            Plan::InstallThenLaunch
        );
    }

    #[test]
    fn place_creates_and_replaces_exe() {
        let dir = crate::testutil::TempDir::new();
        let target = dir.path().join("Focus Guard").join(EXE_NAME);
        let mut v1 = b"MZ".to_vec();
        v1.resize(1024 * 1024 + 10, 1);
        place(&v1, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), v1);
        let mut v2 = b"MZ".to_vec();
        v2.resize(1024 * 1024 + 20, 2);
        place(&v2, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), v2);
        assert!(!target.with_file_name("FocusGuard.new.exe").exists());
    }

    #[test]
    fn autostart_definitions_are_well_formed() {
        let x = task_xml(r"C:\Program Files\Focus Guard\FocusGuard.exe", r"PC\emil");
        assert!(
            x.contains("<Command>C:\\Program Files\\Focus Guard\\FocusGuard.exe</Command>"),
            "{x}"
        );
        assert!(
            x.contains("<Arguments>--autostart</Arguments>")
                && x.contains("<RunLevel>HighestAvailable</RunLevel>")
        );
        assert!(
            x.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"),
            "auch im Akkubetrieb"
        );
        // Start per Klick: ohne Anmelde-Auslöser, ohne --autostart, parallel (zweiter Klick holt das Fenster nach vorne)
        let s = task_xml_for(
            r"C:\Program Files\Focus Guard\FocusGuard.exe",
            r"PC\nutzer",
            false,
        );
        assert!(
            s.contains("<Triggers/>") && !s.contains("LogonTrigger") && !s.contains("--autostart"),
            "{s}"
        );
        assert!(
            s.contains("<MultipleInstancesPolicy>Parallel</MultipleInstancesPolicy>")
                && s.contains("<RunLevel>HighestAvailable</RunLevel>")
        );
        assert!(x.contains("<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>"));
        let p = launch_agent_plist("/Applications/Focus Guard.app");
        assert!(
            p.contains("<string>/Applications/Focus Guard.app</string>")
                && p.contains("<string>--autostart</string>")
        );
        assert!(
            launch_agent_plist("/A&B.app").contains("/A&amp;B.app"),
            "XML-sicher"
        );
    }

    #[test]
    fn running_session_blocks_uninstall() {
        let dir = crate::testutil::TempDir::new();
        assert!(!session_running(dir.path(), 100.0));
        let s = crate::session::State {
            start: 0.0,
            end: 200.0,
            planned_min: 3,
            domains: vec![],
            phone_events: 0,
            false_alarms: 0,
            paused_at: None,
            paused_total: 0.0,
            pauses: 0,
            profile: Default::default(),
            mega: false,
        };
        std::fs::write(
            dir.path().join("session.json"),
            serde_json::to_vec(&s).unwrap(),
        )
        .unwrap();
        assert!(session_running(dir.path(), 100.0));
        assert!(!session_running(dir.path(), 300.0));
    }
}
