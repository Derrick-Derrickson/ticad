//! Design settings that travel with the design (REQ_UI_220, ARCH_IO_002): the project files
//! next to a board, `<name>.kicad_pro`, `<name>.kicad_dru` and `ticad.toml`. User preferences
//! are never read or written here.

mod archive;
pub mod history;
mod inventory;
mod job;
mod job_import;
mod job_run;
mod job_settings;
mod job_template;
pub mod journal;
pub mod materials;
mod pathvars;
mod project;
mod recent;
pub mod review_file;
mod revision;
mod samples;
mod settings;
mod template;
pub mod template_catalogue;
pub mod update_feed;
mod vcs;
mod vcs_git2;
pub mod watch;

pub use archive::{ArchiveError, ArchiveLibraries, ArchiveReport, Unarchived, archive_file_name, archive_project, unarchive_project};
pub use history::{History, HistoryEntry, HistoryError, HistoryKind, HistoryLimits};
pub use inventory::{FileGroup, FileKind, Inventory, InventoryEntry, InventoryWatcher};
pub use job::{JOB_EXT, Job, JobError, JobSchemas, JobSource, JobStep, ParamKind, ParamRule, parse_job_param};
pub use job_import::{DisabledStep, ImportReport, JobTarget, RebasedPath, StepProblem, default_output_dir, import_job, step_problems};
pub use job_run::{
    GeneratedFile, JobCtx, JobMonitor, LOCK_FILE, OutputRecord, StepRecords, StepResult, StepRunner, StepState, read_lock,
    run_job, step_records,
};
pub use job_settings::{BoardSettings, EffectiveSetting, EffectiveSettings, SettingOrigin, layer_settings};
pub use job_template::{
    JobDate, JobTemplates, OutputItem, OutputTemplates, PathTemplateError, Placeholders, TemplateCtx, VarResolver, path_from,
};
pub use journal::{
    AutosaveHistoryPolicy, JOURNAL_MAGIC, Journal, JournalError, JournalFile, JournalFs,
    JournalHeader, RealJournalFs, RecordPayload, board_hash,
};
pub use pathvars::{PROJECT_DIR_VAR, PathVarError, PathVars, read_user_vars, vars_from_table};
pub use project::{Project, ProjectError, write_atomic};
pub use recent::{MAX_RECENT, RecentEntry, RecentProjects};
pub use revision::{RevisionEntry, RevisionInfo};
pub use samples::{Sample, SampleCopy, SampleError, copy_sample, default_copy_dir, list_samples, samples_dir};
pub use settings::{
    ClearancePairSetting, LayerPreset, Minimums, NetClassSetting, ProDimDefaults, ProLayerClassDefaults,
    ProTextGraphicDefaults, Settings, grid_choices, settings_from_json,
};
pub use template::{TemplateError, apply_rule_template, fresh_uuids, fresh_uuids_with, new_from_template, new_from_template_with, rules_target, save_template, strip_for_template, uuids_in};
pub use vcs::{Change, CommitInfo, Committed, FileStatus, Vcs, VcsError, VcsResult, Monitor, Unwatched};
pub use vcs_git2::VcsRepo;
pub use watch::{DirTarget, FileChanged, FileWatcher, WatchTarget, WatchedKind, board_watch_targets};
