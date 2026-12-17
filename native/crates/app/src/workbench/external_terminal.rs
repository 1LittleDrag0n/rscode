use std::path::{Path, PathBuf};

use gpui::{Context, Task, Window};
use serde_json::Value;

use crate::commands::Outcome;
use crate::quick_input::{Entry, Item, Kind, QuickInput, path_label};

use super::Workbench;

/// The external-terminal setting of this platform (`IExternalTerminalSettings` in externalTerminalService.ts).
pub(super) const EXTERNAL_TERMINAL_SETTING: &str = if cfg!(windows) {
    "terminal.external.windowsExec"
} else if cfg!(target_os = "macos") {
    "terminal.external.osxExec"
} else {
    "terminal.external.linuxExec"
};

impl Workbench {
    pub(super) fn register_external_terminal_actions(&mut self) {
        self.commands.register("workbench.action.terminal.openNativeConsole", |workbench, _, window, cx| {
            let cwd = workbench.native_console_cwd(window, cx);
            cx.spawn(async move |workbench, cx| {
                let Some(cwd) = cwd.await else { return };
                workbench.update(cx, |workbench, _| workbench.spawn_external_terminal(cwd)).ok();
            })
            .detach();
            Outcome::done()
        });
        self.commands.register("openInTerminal", |workbench, args, window, cx| workbench.open_resources_in_terminal(&args, false, window, cx));
        self.commands.register("openInIntegratedTerminal", |workbench, args, window, cx| workbench.open_resources_in_terminal(&args, true, window, cx));
    }

    /// externalTerminal.contribution.ts `openNativeConsole`: with several workspace folders the picked one (None when
    /// the pick is dismissed), else the last active workspace root, else the active file's folder, else no cwd, which
    /// `open` turns into the home directory.
    /// A folder of another scheme is not a cwd (`root?.scheme === Schemas.file`): the active file's folder or no cwd.
    pub(super) fn native_console_cwd(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<Option<Option<PathBuf>>> {
        let active = self.editors.active().filter(|editor| editor.document().scheme == "file").map(|editor| editor.document().path.clone());
        let active_folder = active.as_ref().and_then(|file| file.parent().map(Path::to_path_buf));
        if let Some(workspace) = self.workspace().filter(|workspace| workspace.folders.len() > 1).cloned() {
            let items = workspace.folders.iter().enumerate().map(|(index, folder)| {
                Entry::Item(Item { handle: index as i64, label: folder.name.clone(), description: Some(path_label(folder.fs_path(), Some(&workspace))), ..Item::default() })
            });
            let mut input = QuickInput::new(0, Kind::QuickPick);
            input.placeholder = Some(crate::nls::localize_key(Some("vs/workbench/contrib/externalTerminal/electron-browser/externalTerminal.contribution#selectWorkspace"), "Select workspace folder").into_owned());
            input.set_items(items.collect());
            let picked = self.choose(input, window, cx);
            return cx.background_executor().spawn(async move {
                let Ok(Ok(Value::Number(index))) = picked.await else { return None };
                Some(workspace.folders[index.as_u64()? as usize].local_path().map(Path::to_path_buf).or(active_folder))
            });
        }
        let root = self.workspace().and_then(|workspace| {
            let containing = active.as_ref().and_then(|file| workspace.folders.iter().find(|folder| file.starts_with(folder.fs_path())));
            containing.or(workspace.folders.first()).and_then(|folder| folder.local_path()).map(Path::to_path_buf)
        });
        Task::ready(Some(root.or(active_folder)))
    }

    /// externalTerminal.contribution.ts `openInTerminal` and `openInIntegratedTerminal`: a terminal in each distinct
    /// folder of the resources, a file's parent for a file.
    fn open_resources_in_terminal(&mut self, args: &[Value], integrated: bool, window: &mut Window, cx: &mut Context<Self>) -> Outcome {
        let mut cwds: Vec<PathBuf> = Vec::new();
        for resource in self.multi_selected_resources(args, window) {
            let cwd = if resource.is_dir() { resource } else { resource.parent().map(Path::to_path_buf).unwrap_or(resource) };
            if !cwds.contains(&cwd) {
                cwds.push(cwd);
            }
        }
        for cwd in cwds {
            match integrated {
                true => self.create_terminal_in(cwd, window, cx),
                false => self.spawn_external_terminal(Some(cwd)),
            }
        }
        Outcome::done()
    }

    pub(super) fn spawn_external_terminal(&mut self, cwd: Option<PathBuf>) {
        #[cfg(target_os = "windows")]
        let cwd = cwd.map(|cwd| uppercase_windows_drive(&cwd));
        let exec = self.setting(EXTERNAL_TERMINAL_SETTING);
        let (program, args) = open_terminal_command(exec.as_str(), cwd.as_deref());
        let mut command = std::process::Command::new(&program);
        command.args(&args);
        if let Some(cwd) = &cwd {
            command.current_dir(cwd);
        }
        // Node's `detached: true` on Windows: DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP.
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x8 | 0x200);
        }
        for (key, _) in std::env::vars_os() {
            if key.to_str().is_some_and(crate::terminal::sanitized_away) {
                command.env_remove(key);
            }
        }
        match command.spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }
}

/// `WindowsExternalTerminalService.spawnTerminal`: make the drive letter uppercase (see #9448).
#[cfg(target_os = "windows")]
fn uppercase_windows_drive(cwd: &Path) -> PathBuf {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    let mut wide: Vec<u16> = cwd.as_os_str().encode_wide().collect();
    if wide.len() >= 2 && wide[1] == u16::from(b':') && (u16::from(b'a')..=u16::from(b'z')).contains(&wide[0]) {
        wide[0] -= u16::from(b'a' - b'A');
    }
    PathBuf::from(std::ffi::OsString::from_wide(&wide))
}

/// `WindowsExternalTerminalService.spawnTerminal`: `cmd.exe /c start /wait <windowsExec>`, with `-d .` for
/// Windows Terminal and the folder as the argument for cmder.
#[cfg(target_os = "windows")]
pub(super) fn open_terminal_command(exec: Option<&str>, cwd: Option<&Path>) -> (String, Vec<String>) {
    let exec = exec.filter(|exec| !exec.is_empty()).map(str::to_owned).unwrap_or_else(config::external_terminal::default_windows_terminal);
    let cwd = cwd.map(uppercase_windows_drive);
    let cwd = cwd.as_deref();
    // `path.basename(exec, '.exe').toLowerCase()`
    let name = Path::new(&exec).file_stem().map(|name| name.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if name == "cmder" {
        let args = cwd.map(|cwd| vec![cwd.to_string_lossy().into_owned()]).unwrap_or_default();
        return (exec, args);
    }
    let mut args = vec!["/c".to_owned(), "start".to_owned(), "/wait".to_owned()];
    if exec.contains(' ') {
        // The first quoted argument of `start` is the window title (#6590).
        args.push(exec.clone());
    }
    args.push(exec);
    if name == "wt" {
        args.push("-d .".to_owned());
    }
    let shell = std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".to_owned());
    (shell, args)
}

/// `MacExternalTerminalService.spawnTerminal`: `/usr/bin/open -a <osxExec> [cwd]`.
#[cfg(target_os = "macos")]
pub(super) fn open_terminal_command(exec: Option<&str>, cwd: Option<&Path>) -> (String, Vec<String>) {
    let terminal_app = exec.filter(|exec| !exec.is_empty()).unwrap_or(config::external_terminal::DEFAULT_TERMINAL_OSX);
    let mut args = vec!["-a".to_owned(), terminal_app.to_owned()];
    if let Some(cwd) = cwd {
        args.push(cwd.to_string_lossy().into_owned());
    }
    ("/usr/bin/open".to_owned(), args)
}

/// `LinuxExternalTerminalService.spawnTerminal`: `<linuxExec>` with the folder as cwd, and
/// `--working-directory=<cwd>` for ghostty.
#[cfg(target_os = "linux")]
pub(super) fn open_terminal_command(exec: Option<&str>, cwd: Option<&Path>) -> (String, Vec<String>) {
    let default = config::external_terminal::default_linux_terminal();
    let exec = exec.filter(|exec| !exec.is_empty()).unwrap_or(default.as_str());
    let ghostty = Path::new(exec).file_name().is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("ghostty"));
    let args = match (ghostty, cwd) {
        (true, Some(cwd)) => vec![format!("--working-directory={}", cwd.display())],
        _ => Vec::new(),
    };
    (exec.to_owned(), args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn open_terminal_command_defaults_to_terminal_app() {
        let (program, args) = open_terminal_command(None, Some(Path::new("/work")));
        assert_eq!(program, "/usr/bin/open");
        assert_eq!(args, ["-a", "Terminal.app", "/work"]);
        assert_eq!(open_terminal_command(Some(""), None).1, ["-a", "Terminal.app"]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn open_terminal_command_uses_osx_exec() {
        let (_, args) = open_terminal_command(Some("iTerm.app"), None);
        assert_eq!(args, ["-a", "iTerm.app"]);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn open_terminal_command_runs_cmd_start_with_windows_exec() {
        let (program, args) = open_terminal_command(Some(r"C:\Windows\System32\wt.exe"), None);
        assert_eq!(program, std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".to_owned()));
        assert_eq!(args, ["/c", "start", "/wait", r"C:\Windows\System32\wt.exe", "-d ."]);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn open_terminal_command_uppercases_the_drive_letter() {
        let (_, args) = open_terminal_command(Some("cmder"), Some(Path::new("c:/work")));
        assert_eq!(args, ["C:/work"]);
        assert_eq!(uppercase_windows_drive(Path::new("d:\\work")), PathBuf::from("D:\\work"));
        assert_eq!(uppercase_windows_drive(Path::new(r"\\server\share")), PathBuf::from(r"\\server\share"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn open_terminal_command_runs_linux_exec() {
        let (program, args) = open_terminal_command(Some("konsole"), Some(Path::new("/work")));
        assert_eq!(program, "konsole");
        assert!(args.is_empty());
        let (program, args) = open_terminal_command(Some("ghostty"), Some(Path::new("/work")));
        assert_eq!(program, "ghostty");
        assert_eq!(args, ["--working-directory=/work"]);
        let (program, _) = open_terminal_command(None, None);
        assert_eq!(program, config::external_terminal::default_linux_terminal());
    }

    /// externalTerminal.contribution.ts `openNativeConsole`: several workspace folders ask with a folder pick.
    #[gpui::test]
    fn open_native_console_picks_a_folder_in_a_multi_root_workspace(cx: &mut gpui::TestAppContext) {
        let app_root = Path::new(env!("VSCODE_SRC")).to_path_buf();
        let themes = exthost::scan::scan_extension(&app_root.join("extensions/theme-defaults"), true).unwrap();
        let theme = crate::theme::load_theme(&[themes], "Dark Modern").unwrap();
        let dir = std::env::temp_dir().join(format!("code-gpui-native-console-{}", std::process::id()));
        let (one, two) = (dir.join("one"), dir.join("two"));
        std::fs::create_dir_all(&one).unwrap();
        std::fs::create_dir_all(&two).unwrap();
        let mut workspace = config::workspace::Workspace::folder(one);
        workspace.folders.push(config::workspace::WorkspaceFolder::file(two.clone(), "two".into()));
        let (sender, _messages) = std::sync::mpsc::channel();
        let (workbench, cx) = cx.add_window_view(|_, cx| {
            Workbench::new(theme, app_root.clone(), Some(workspace), crate::languages::Languages::new(&[]), crate::default_settings(), crate::host_sync::HostSync::new(sender), cx)
        });

        let cwd = workbench.update_in(cx, |workbench, window, cx| workbench.native_console_cwd(window, cx));
        cx.run_until_parked();
        let (placeholder, labels) = workbench.read_with(cx, |workbench, _| {
            let input = workbench.quick_inputs.current().expect("the folder pick");
            let labels = input.items().iter().filter_map(|entry| match entry {
                Entry::Item(item) => Some((item.label.clone(), item.description.clone())),
                _ => None,
            });
            (input.placeholder.clone(), labels.collect::<Vec<_>>())
        });
        assert_eq!(placeholder.as_deref(), Some("Select workspace folder"));
        assert_eq!(labels, [("one".to_string(), Some("one".to_string())), ("two".to_string(), Some("two".to_string()))]);
        workbench.update_in(cx, |workbench, window, cx| {
            _ = workbench.execute_command("quickInput.next", vec![], window, cx);
        });
        cx.run_until_parked();
        workbench.update_in(cx, |workbench, window, cx| _ = workbench.execute_command("workbench.action.acceptSelectedQuickOpenItem", vec![], window, cx));
        cx.run_until_parked();
        assert_eq!(futures::executor::block_on(cwd), Some(Some(two)));

        let dismissed = workbench.update_in(cx, |workbench, window, cx| workbench.native_console_cwd(window, cx));
        cx.run_until_parked();
        workbench.update_in(cx, |workbench, window, cx| _ = workbench.execute_command("workbench.action.closeQuickOpen", vec![], window, cx));
        cx.run_until_parked();
        assert_eq!(futures::executor::block_on(dismissed), None, "a dismissed pick opens no terminal");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
