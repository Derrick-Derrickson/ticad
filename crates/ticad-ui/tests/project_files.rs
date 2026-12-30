//! The Project Files tree widget (T4.103, ARCH_IO_007): the version-control status of each file
//! of the project, hosted in a panel of the real shell.

mod common;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::time::{Duration, Instant};

use common::{AccessibleNode, UiTestKit};
use ticad_engine::command::{Params, Value};
use ticad_ui::app::{DockSide, ShellState};
use ticad_ui::panels::Panel;
use ticad_ui::widgets::project_files::{FileState, ProjectFiles, ProjectFilesAction};

const BOARD: &str = "(kicad_pcb (version 20240108) (generator \"pcbnew\") (generator_version \"8.0\")\n\
  (general (thickness 1.6)) (paper \"A4\")\n\
  (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (44 \"Edge.Cuts\" user))\n  (net 0 \"\"))\n";

#[derive(Default)]
struct Hosted {
    tree: ProjectFiles,
    actions: Vec<ProjectFilesAction>,
}

struct Host(Rc<RefCell<Hosted>>);

impl Panel for Host {
    fn id(&self) -> &str {
        "project_files_host"
    }
    fn title(&self) -> String {
        "Host".to_owned()
    }
    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let hosted = &mut *self.0.borrow_mut();
        hosted.actions.extend(hosted.tree.show(ui, state));
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad-ui-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git(dir: &Path, args: &[&str]) -> bool {
    Command::new("git").current_dir(dir).args(args).output().expect("run git").status.success()
}

fn write(dir: &Path, name: &str, text: &str) {
    std::fs::write(dir.join(name), text).expect("write file");
}

fn open(board: &Path) -> (UiTestKit, Rc<RefCell<Hosted>>) {
    let mut kit = UiTestKit::new(Some(board), [1280, 800]).expect("kit");
    let hosted = Rc::new(RefCell::new(Hosted::default()));
    kit.shell_mut().add_panel(Box::new(Host(hosted.clone())), DockSide::Trailing);
    kit.render_initial();
    (kit, hosted)
}

/// Run frames until the tree shows `path` in `state`.
fn wait(kit: &mut UiTestKit, hosted: &Rc<RefCell<Hosted>>, path: &str, state: FileState) {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        let found = hosted.borrow().tree.state_of(path);
        if found == Some(state) {
            break;
        }
        assert!(Instant::now() < end, "{path}: expected {state:?}, found {found:?}");
        kit.step_frame();
        std::thread::sleep(Duration::from_millis(10));
    }
    kit.settle();
}

fn node(kit: &UiTestKit, name: &str) -> AccessibleNode {
    kit.find_by_name(name).unwrap_or_else(|| panic!("no widget named {name:?}"))
}

/// The status text and the status icon on the row of file `name`.
fn row(kit: &UiTestKit, name: &str, status: &str) -> (AccessibleNode, AccessibleNode) {
    let y = node(kit, name).bounds.expect("bounds").center().y;
    let on_row: Vec<_> = kit
        .find_all_by_name(status)
        .into_iter()
        .filter(|n| n.bounds.is_some_and(|b| (b.center().y - y).abs() < 6.0))
        .collect();
    let icon = on_row.iter().find(|n| n.role == egui::accesskit::Role::Image);
    let text = on_row.iter().find(|n| n.role == egui::accesskit::Role::Label);
    match (text, icon) {
        (Some(text), Some(icon)) => (text.clone(), icon.clone()),
        _ => panic!("row {name:?} does not show {status:?} as icon and text: {on_row:?}"),
    }
}

/// Right-click the row of file `name` and choose `item` from its menu.
fn menu(kit: &mut UiTestKit, name: &str, item: &str) {
    let pos = node(kit, name).bounds.expect("bounds").center();
    kit.feed_event(egui::Event::PointerMoved(pos));
    for pressed in [true, false] {
        kit.feed_event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    kit.settle();
    kit.click_by_name(item).expect("menu item");
}

#[test]
fn version_control_status_shown_for_each_project_file() {
    let tmp = TempDir::new("project-files");
    // The project is a folder of the repository, so paths differ between the two.
    let (repo, project) = (tmp.0.clone(), tmp.0.join("hw"));
    std::fs::create_dir_all(project.join("lib.pretty")).expect("dirs");
    for name in ["clean.txt", "changed.txt", "staged.txt", "conflict.txt", "lib.pretty/R.kicad_mod"] {
        write(&project, name, "base\n");
    }
    write(&project, "board.kicad_pcb", BOARD);
    write(&repo, ".gitignore", "*.log\n");
    assert!(git(&repo, &["init", "-q"]));
    for (key, value) in [("user.name", "Test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false"), ("core.hooksPath", "no-hooks")] {
        assert!(git(&repo, &["config", key, value]));
    }
    assert!(git(&repo, &["symbolic-ref", "HEAD", "refs/heads/main"]));
    assert!(git(&repo, &["add", "-A"]));
    assert!(git(&repo, &["commit", "-q", "-m", "base"]));

    let (mut kit, hosted) = open(&project.join("board.kicad_pcb"));
    wait(&mut kit, &hosted, "clean.txt", FileState::Unmodified);
    wait(&mut kit, &hosted, "lib.pretty/R.kicad_mod", FileState::Unmodified);

    // Changes on disk are followed.
    write(&project, "changed.txt", "changed\n");
    write(&project, "staged.txt", "changed\n");
    write(&project, "new.txt", "new\n");
    write(&project, "debug.log", "log\n");
    wait(&mut kit, &hosted, "changed.txt", FileState::Modified);
    wait(&mut kit, &hosted, "staged.txt", FileState::Modified);
    wait(&mut kit, &hosted, "new.txt", FileState::Untracked);
    wait(&mut kit, &hosted, "debug.log", FileState::Ignored);

    // Stage and Unstage from the menu; a commit is followed too.
    menu(&mut kit, "staged.txt", "Stage");
    wait(&mut kit, &hosted, "staged.txt", FileState::Staged);
    menu(&mut kit, "staged.txt", "Unstage");
    wait(&mut kit, &hosted, "staged.txt", FileState::Modified);
    menu(&mut kit, "staged.txt", "Stage");
    wait(&mut kit, &hosted, "staged.txt", FileState::Staged);
    let message = Params::new().with("message", Value::Text("second".into()));
    kit.shell_mut().state.send_command("git.commit", message);
    wait(&mut kit, &hosted, "staged.txt", FileState::Unmodified);

    menu(&mut kit, "board.kicad_pcb", "Compare With Last Commit");
    assert_eq!(hosted.borrow().actions, [ProjectFilesAction::CompareWithLastCommit("hw/board.kicad_pcb".into())]);

    // A merge conflict made outside ticad.
    assert!(git(&repo, &["checkout", "-q", "-b", "other"]));
    write(&project, "conflict.txt", "theirs\n");
    assert!(git(&repo, &["commit", "-q", "-m", "theirs", "hw/conflict.txt"]));
    assert!(git(&repo, &["checkout", "-q", "main"]));
    write(&project, "conflict.txt", "ours\n");
    assert!(git(&repo, &["commit", "-q", "-m", "ours", "hw/conflict.txt"]));
    assert!(!git(&repo, &["merge", "-q", "other"]), "the merge must conflict");
    wait(&mut kit, &hosted, "conflict.txt", FileState::Conflicted);
    write(&project, "staged.txt", "again\n");
    wait(&mut kit, &hosted, "staged.txt", FileState::Modified);
    menu(&mut kit, "staged.txt", "Stage");
    wait(&mut kit, &hosted, "staged.txt", FileState::Staged);

    // All six states at once, each as its own icon and its own text.
    let screen = kit.screenshot();
    let mut icons = Vec::new();
    for (name, status) in [
        ("clean.txt", "Unmodified"),
        ("changed.txt", "Modified"),
        ("staged.txt", "Staged"),
        ("new.txt", "Untracked"),
        ("debug.log", "Ignored"),
        ("conflict.txt", "Conflicted"),
    ] {
        let (_, icon) = row(&kit, name, status);
        let pixels = screen.crop(icon.bounds.expect("icon bounds"));
        assert!(pixels.rgba.chunks(4).any(|p| p != &pixels.rgba[..4]), "{status}: the icon is not drawn");
        // The shape alone, whatever its colour.
        let shape: Vec<bool> = pixels.rgba.chunks(4).map(|p| p != &pixels.rgba[..4]).collect();
        assert!(!icons.contains(&shape), "{status}: the icon has the shape of another state's");
        icons.push(shape);
    }

    // Staging a new file, here from the command line, is followed.
    assert!(git(&repo, &["add", "hw/new.txt"]));
    wait(&mut kit, &hosted, "new.txt", FileState::Staged);
}

#[test]
fn project_files_without_repository_offers_init() {
    let tmp = TempDir::new("project-files-no-repo");
    write(&tmp.0, "board.kicad_pcb", BOARD);
    let (mut kit, hosted) = open(&tmp.0.join("board.kicad_pcb"));
    let placeholder = "This project is not in a Git repository.";
    let end = Instant::now() + Duration::from_secs(30);
    while kit.find_by_name(placeholder).is_none() {
        assert!(Instant::now() < end, "no placeholder");
        kit.step_frame();
        std::thread::sleep(Duration::from_millis(10));
    }
    kit.settle();
    kit.click_by_name("Initialise Git Repository").expect("init button");
    wait(&mut kit, &hosted, "board.kicad_pcb", FileState::Untracked);
    assert!(tmp.0.join(".git").is_dir());
}
