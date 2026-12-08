use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use hive_orchestrator::engine::{self, Outcome};
use hive_orchestrator::files::{
    self, FEEDBACK_FILE, MERGE_BRIEF, MERGE_FILE, PLAN_FILE, RESULT_FILE, REVIEW_BRIEF, REVIEW_FILE,
};
use hive_orchestrator::run::Changes;
use hive_orchestrator::tokens::{self, Tokens};
use hive_orchestrator::{Action, AgentDef, Run, TaskState, Team, prompts};
use hiveui::r#async::{SpawnedFutureHandle, Timer};
use hiveui::{AppContext, Entity, EntityId, ModelContext, SingletonEntity, WindowId};
use instant::Instant;

use crate::agents::launch::{self, LaunchAgent, LaunchSlot};
use crate::agents::review;
use crate::workspace::WorkspaceRegistry;

const TICK: Duration = Duration::from_secs(2);
const TOKENS_EVERY: Duration = Duration::from_secs(30);
const CTRL_C: u8 = 0x03;
const ENTER: u8 = b'\r';

#[derive(Clone, Debug)]
pub struct TeamRequest {
    pub repo: PathBuf,
    pub base: String,
    pub task: String,
    pub team: Team,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Seat {
    Lead,
    Worker(usize),
    Reviewer(usize),
}

pub enum OrchestratorEvent {
    Changed,
    Failed(String),
}

pub struct Orchestrator {
    runs: Vec<Run>,
    saved: HashMap<String, String>,
    seats: HashMap<(String, Seat), EntityId>,
    windows: HashMap<String, WindowId>,
    used_ports: HashSet<u16>,
    tick: Option<SpawnedFutureHandle>,
    tokens_at: HashMap<String, Instant>,
    pending: Vec<(String, Vec<Action>)>,
}

fn now_secs() -> u64 {
    review::now_secs()
}

fn worktree_path(repo: &Path, branch: &str) -> PathBuf {
    crate::tab_configs::tab_config::generated_worktree_path(repo, &engine::worktree_name(branch))
}

fn index_dir() -> Option<PathBuf> {
    LaunchAgent::config_dir()
}

impl Orchestrator {
    pub fn new(ctx: &mut ModelContext<Self>) -> Self {
        let mut runs: Vec<Run> = index_dir()
            .filter(|_| !cfg!(test))
            .map(|dir| files::load_index(&dir))
            .unwrap_or_default()
            .iter()
            .filter_map(|path| files::load_run(path))
            .collect();
        runs.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        let saved = runs
            .iter()
            .filter_map(|run| Some((run.id.clone(), serde_json::to_string(run).ok()?)))
            .collect();
        let mut me = Self {
            runs,
            saved,
            seats: HashMap::new(),
            windows: HashMap::new(),
            used_ports: HashSet::new(),
            tick: None,
            tokens_at: HashMap::new(),
            pending: Vec::new(),
        };
        let now = now_secs();
        let resumed: Vec<(String, Vec<Action>)> = me
            .runs
            .iter_mut()
            .filter(|run| run.is_active())
            .map(|run| (run.id.clone(), engine::resume(run, now)))
            .collect();
        me.pending = resumed;
        me.ensure_ticking(ctx);
        me
    }

    pub fn runs(&self) -> &[Run] {
        &self.runs
    }

    pub fn run(&self, id: &str) -> Option<&Run> {
        self.runs.iter().find(|run| run.id == id)
    }

    fn run_mut(&mut self, id: &str) -> Option<&mut Run> {
        self.runs.iter_mut().find(|run| run.id == id)
    }

    pub fn active_count(&self) -> usize {
        self.runs.iter().filter(|run| run.is_active()).count()
    }

    pub fn seat_label(&self, terminal: EntityId) -> Option<String> {
        let ((run_id, seat), _) = self.seats.iter().find(|(_, id)| **id == terminal)?;
        let run = self.run(run_id)?;
        let task = hive_orchestrator::run::slug(&run.task, 24);
        Some(match seat {
            Seat::Lead => format!("Lead · {task}"),
            Seat::Worker(n) => format!("Part {n} · {task}"),
            Seat::Reviewer(n) => format!("Review {n} · {task}"),
        })
    }

    pub fn seat(&self, run_id: &str, seat: Seat) -> Option<EntityId> {
        self.seats.get(&(run_id.to_owned(), seat)).copied()
    }

    pub fn start(
        &mut self,
        request: TeamRequest,
        window: Option<WindowId>,
        ctx: &mut ModelContext<Self>,
    ) {
        let repo = request.repo.clone();
        let base = request.base.clone();
        ctx.spawn(
            async move {
                let sha = ops::resolve_commit(&repo, &base).await?;
                let common = ops::git_common_dir(&repo).await?;
                files::exclude_hive_dir(&common)?;
                Ok::<String, String>(sha)
            },
            move |me, base_sha, ctx| match base_sha {
                Ok(base_sha) => me.create_run(request, base_sha, window, ctx),
                Err(error) => ctx.emit(OrchestratorEvent::Failed(format!(
                    "Couldn't start the team: {error}"
                ))),
            },
        );
    }

    fn create_run(
        &mut self,
        request: TeamRequest,
        base_sha: String,
        window: Option<WindowId>,
        ctx: &mut ModelContext<Self>,
    ) {
        let now = now_secs();
        let mut id = hive_orchestrator::run::run_id(now, &request.task);
        while self.run(&id).is_some() {
            id.push('x');
        }
        let run = Run::new(
            id.clone(),
            request.task,
            request.repo,
            request.base,
            base_sha,
            request.team,
            now,
        );
        match files::save_run(&run) {
            Ok(path) => {
                if let Some(dir) = index_dir()
                    && let Err(error) = files::add_to_index(&dir, &path)
                {
                    log::warn!("Orchestrator: {error}");
                }
            }
            Err(error) => {
                ctx.emit(OrchestratorEvent::Failed(error));
                return;
            }
        }
        if let Some(window) = window {
            self.windows.insert(id.clone(), window);
        }
        self.runs.insert(0, run);
        self.advance(ctx);
        self.ensure_ticking(ctx);
    }

    pub fn replay(&mut self, run_id: &str, window: Option<WindowId>, ctx: &mut ModelContext<Self>) {
        let Some(run) = self.run(run_id) else {
            return;
        };
        let request = TeamRequest {
            repo: run.repo.clone(),
            base: run.base.clone(),
            task: run.task.clone(),
            team: run.team.clone(),
        };
        self.start(request, window, ctx);
    }

    pub fn set_paused(&mut self, run_id: &str, paused: bool, ctx: &mut ModelContext<Self>) {
        if let Some(run) = self.run_mut(run_id) {
            engine::set_paused(run, paused, now_secs());
        }
        self.advance(ctx);
    }

    pub fn stop(&mut self, run_id: &str, ctx: &mut ModelContext<Self>) {
        let actions = self
            .run_mut(run_id)
            .map(|run| engine::stop(run, now_secs()))
            .unwrap_or_default();
        self.execute(run_id, actions, ctx);
        self.persist();
        ctx.emit(OrchestratorEvent::Changed);
    }

    pub fn approve(&mut self, run_id: &str, n: usize, ctx: &mut ModelContext<Self>) {
        let actions = self
            .run_mut(run_id)
            .map(|run| engine::approve(run, n, now_secs()))
            .unwrap_or_default();
        self.execute(run_id, actions, ctx);
        self.advance(ctx);
    }

    pub fn request_changes(
        &mut self,
        run_id: &str,
        n: usize,
        note: String,
        ctx: &mut ModelContext<Self>,
    ) {
        if note.trim().is_empty() {
            return;
        }
        let actions = self
            .run_mut(run_id)
            .map(|run| engine::request_changes(run, n, note, now_secs()))
            .unwrap_or_default();
        self.execute(run_id, actions, ctx);
        self.advance(ctx);
    }

    pub fn retry(&mut self, run_id: &str, n: usize, ctx: &mut ModelContext<Self>) {
        let actions = self
            .run_mut(run_id)
            .map(|run| {
                let exists = run.task(n).is_some_and(|t| t.worktree.exists());
                engine::retry(run, n, exists, now_secs())
            })
            .unwrap_or_default();
        self.execute(run_id, actions, ctx);
        self.advance(ctx);
    }

    pub fn stop_task(&mut self, run_id: &str, n: usize, ctx: &mut ModelContext<Self>) {
        let actions = self
            .run_mut(run_id)
            .map(|run| engine::stop_task(run, n, now_secs()))
            .unwrap_or_default();
        self.execute(run_id, actions, ctx);
        self.advance(ctx);
    }

    pub fn clean_up(&mut self, run_id: &str, ctx: &mut ModelContext<Self>) {
        let Some(run) = self.run(run_id).cloned() else {
            return;
        };
        if run.is_active() || run.cleaned {
            return;
        }
        let id = run_id.to_owned();
        ctx.spawn(
            async move { ops::clean_up(&run).await },
            move |me, result, ctx| {
                if let Some(run) = me.run_mut(&id) {
                    match result {
                        Ok(count) => {
                            run.cleaned = true;
                            run.log(
                                now_secs(),
                                format!(
                                    "Removed {count} worktree{}; the team branch stays",
                                    if count == 1 { "" } else { "s" }
                                ),
                            );
                        }
                        Err(error) => run.log(now_secs(), format!("Clean up failed: {error}")),
                    }
                }
                me.persist();
                ctx.emit(OrchestratorEvent::Changed);
            },
        );
    }

    pub fn forget(&mut self, run_id: &str, ctx: &mut ModelContext<Self>) {
        let Some(index) = self
            .runs
            .iter()
            .position(|run| run.id == run_id && !run.is_active())
        else {
            return;
        };
        let run = self.runs.remove(index);
        self.saved.remove(&run.id);
        if let Some(dir) = index_dir() {
            let run_file = files::run_dir(&run.repo, &run.id).join(files::RUN_FILE);
            let paths: Vec<PathBuf> = files::load_index(&dir)
                .into_iter()
                .filter(|p| *p != run_file)
                .collect();
            let _ = files::save_index(&dir, &paths);
        }
        ctx.emit(OrchestratorEvent::Changed);
    }

    pub fn open_diff(&mut self, run_id: &str, n: usize, ctx: &mut ModelContext<Self>) {
        let Some(run) = self.run(run_id) else {
            return;
        };
        let Some(task) = run.task(n) else {
            return;
        };
        let cwd = task.worktree.clone();
        let command = review::diff_command(&run.base_sha);
        let title = format!("Diff · part {n}");
        if let Some(workspace) = self.workspace(run_id, ctx) {
            workspace.update(ctx, |workspace, ctx| {
                workspace.open_command_tab(cwd, title, command, ctx);
            });
        }
    }

    fn ensure_ticking(&mut self, ctx: &mut ModelContext<Self>) {
        if self.tick.is_some() || self.active_count() == 0 {
            return;
        }
        self.tick = Some(ctx.spawn(
            async {
                Timer::after(TICK).await;
            },
            |me, _, ctx| {
                me.tick = None;
                me.advance(ctx);
                me.ensure_ticking(ctx);
            },
        ));
    }

    fn advance(&mut self, ctx: &mut ModelContext<Self>) {
        for (id, actions) in std::mem::take(&mut self.pending) {
            self.execute(&id, actions, ctx);
        }
        let now = now_secs();
        let ids: Vec<String> = self
            .runs
            .iter()
            .filter(|run| run.is_active())
            .map(|run| run.id.clone())
            .collect();
        for id in ids {
            let Some(run) = self.run_mut(&id) else {
                continue;
            };
            let seen = files::observe(run);
            let repo = run.repo.clone();
            let actions = engine::step(run, &seen, now, |branch| worktree_path(&repo, branch));
            self.execute(&id, actions, ctx);
        }
        self.refresh_tokens(ctx);
        self.persist();
        ctx.emit(OrchestratorEvent::Changed);
        self.ensure_ticking(ctx);
    }

    fn apply(&mut self, run_id: &str, outcome: Outcome, ctx: &mut ModelContext<Self>) {
        let actions = self
            .run_mut(run_id)
            .map(|run| engine::apply(run, outcome, now_secs()))
            .unwrap_or_default();
        self.execute(run_id, actions, ctx);
        self.advance(ctx);
    }

    fn persist(&mut self) {
        for run in &self.runs {
            let Ok(json) = serde_json::to_string(run) else {
                continue;
            };
            if self.saved.get(&run.id) == Some(&json) {
                continue;
            }
            match files::save_run(run) {
                Ok(_) => {
                    self.saved.insert(run.id.clone(), json);
                }
                Err(error) => log::warn!("Orchestrator: {error}"),
            }
        }
    }

    fn note(&mut self, run_id: &str, text: String) {
        if let Some(run) = self.run_mut(run_id) {
            run.log(now_secs(), text);
        }
    }

    fn execute(&mut self, run_id: &str, actions: Vec<Action>, ctx: &mut ModelContext<Self>) {
        for action in actions {
            self.execute_one(run_id, action, ctx);
        }
    }

    fn execute_one(&mut self, run_id: &str, action: Action, ctx: &mut ModelContext<Self>) {
        let Some(run) = self.run(run_id).cloned() else {
            return;
        };
        let id = run_id.to_owned();
        match action {
            Action::PrepareTeam => {
                let branch = engine::integration_branch(&run);
                let path = worktree_path(&run.repo, &branch);
                ctx.spawn(
                    async move { ops::prepare_team(&run, branch, path).await },
                    move |me, result, ctx| me.apply(&id, Outcome::TeamReady(result), ctx),
                );
            }
            Action::StartLead => {
                let Some(integration) = &run.integration else {
                    return;
                };
                let title = format!("Lead · {}", hive_orchestrator::run::slug(&run.task, 20));
                self.open_seat(
                    &run,
                    Seat::Lead,
                    &run.team.lead,
                    integration.worktree.clone(),
                    title,
                    prompts::lead_launch(),
                    ctx,
                );
            }
            Action::NudgeLead(error) => {
                if let Some(integration) = &run.integration {
                    files::archive(
                        &files::handoff(&integration.worktree, PLAN_FILE),
                        &files::run_dir(&run.repo, &run.id),
                        "plan-invalid",
                    );
                }
                let message = prompts::nudge_plan(&error);
                if !self.send_to_seat(&id, Seat::Lead, &message, ctx)
                    && let Some(integration) = &run.integration
                {
                    let title = format!("Lead · {}", hive_orchestrator::run::slug(&run.task, 20));
                    self.open_seat(
                        &run,
                        Seat::Lead,
                        &run.team.lead,
                        integration.worktree.clone(),
                        title,
                        format!("{} {message}", prompts::lead_launch()),
                        ctx,
                    );
                }
            }
            Action::PrepareTask(n) => {
                ctx.spawn(
                    async move { ops::prepare_task(&run, n).await },
                    move |me, result, ctx| me.apply(&id, Outcome::TaskPrepared(n, result), ctx),
                );
            }
            Action::StartWorker(n) => {
                let Some(task) = run.task(n) else {
                    return;
                };
                let mut prompt = prompts::worker_launch();
                if files::handoff(&task.worktree, FEEDBACK_FILE).exists() {
                    prompt.push(' ');
                    prompt.push_str(&prompts::changes_message());
                }
                let title = format!("Part {n} · {}", task.worker.id);
                self.open_seat(
                    &run,
                    Seat::Worker(n),
                    &task.worker,
                    task.worktree.clone(),
                    title,
                    prompt,
                    ctx,
                );
            }
            Action::StartReviewer(n) => {
                let Some(task) = run.task(n).cloned() else {
                    return;
                };
                let base_sha = run.base_sha.clone();
                ctx.spawn(
                    async move {
                        let message = format!("Part {}: {}", task.n, task.title);
                        let committed = ops::commit_all(&task.worktree, &message).await;
                        let changes = ops::changes(&task.worktree, &base_sha).await;
                        (committed, changes)
                    },
                    move |me, (committed, changes), ctx| {
                        if let Err(error) = committed {
                            me.note(&id, format!("Couldn't commit part {n}: {error}"));
                        }
                        me.start_reviewer(&id, n, changes, ctx);
                    },
                );
            }
            Action::SendChanges { n, note } => self.send_changes(&run, n, note, ctx),
            Action::MergeTask(n) => {
                let (Some(task), Some(integration)) =
                    (run.task(n).cloned(), run.integration.clone())
                else {
                    return;
                };
                ctx.spawn(
                    async move { ops::merge(&integration.worktree, &task).await },
                    move |me, result, ctx| me.apply(&id, Outcome::Merge(n, result), ctx),
                );
            }
            Action::StartLeadMerge(n) => {
                let (Some(task), Some(integration)) = (run.task(n), run.integration.as_ref())
                else {
                    return;
                };
                let brief = prompts::merge_brief(&run, task, &integration.branch);
                let _ = std::fs::remove_file(files::handoff(&integration.worktree, MERGE_FILE));
                if let Err(error) =
                    files::write(&files::handoff(&integration.worktree, MERGE_BRIEF), &brief)
                {
                    self.note(&id, error);
                    return;
                }
                let message = prompts::merge_launch();
                if !self.send_to_seat(&id, Seat::Lead, &message, ctx) {
                    let title = format!("Lead · {}", hive_orchestrator::run::slug(&run.task, 20));
                    self.open_seat(
                        &run,
                        Seat::Lead,
                        &run.team.lead,
                        integration.worktree.clone(),
                        title,
                        message,
                        ctx,
                    );
                }
            }
            Action::CheckMerge(n) => {
                let (Some(task), Some(integration)) =
                    (run.task(n).cloned(), run.integration.clone())
                else {
                    return;
                };
                files::archive(
                    &files::handoff(&integration.worktree, MERGE_FILE),
                    &files::task_archive(&run, n),
                    "merge",
                );
                ctx.spawn(
                    async move { ops::check_merge(&integration.worktree, &task.branch).await },
                    move |me, result, ctx| me.apply(&id, Outcome::Merge(n, result), ctx),
                );
            }
            Action::StopTask(n) => {
                for seat in [Seat::Worker(n), Seat::Reviewer(n)] {
                    self.interrupt(&id, seat, ctx);
                }
            }
            Action::StopAgents => {
                let seats: Vec<Seat> = self
                    .seats
                    .keys()
                    .filter(|(run_id, _)| *run_id == id)
                    .map(|(_, seat)| *seat)
                    .collect();
                for seat in seats {
                    self.interrupt(&id, seat, ctx);
                }
            }
            Action::Finish => {
                if let Some(integration) = &run.integration {
                    let record = review::RunRecord {
                        id: run.id.clone(),
                        task: run.task.clone(),
                        repo: run.repo.clone(),
                        base: run.base.clone(),
                        base_sha: run.base_sha.clone(),
                        created_at: run.created_at,
                        agents: vec![review::RunAgent {
                            agent: format!("{} (team)", run.team.name),
                            branch: integration.branch.clone(),
                            worktree: integration.worktree.clone(),
                            state: review::AgentState::Open,
                        }],
                    };
                    if let Err(error) = review::save_run(&record) {
                        self.note(&id, format!("Couldn't add the run to Review: {error}"));
                    }
                }
                self.tokens_at.remove(&id);
            }
        }
    }

    fn start_reviewer(
        &mut self,
        run_id: &str,
        n: usize,
        changes: Option<Changes>,
        ctx: &mut ModelContext<Self>,
    ) {
        let Some(run) = self.run_mut(run_id) else {
            return;
        };
        if let Some(task) = run.task_mut(n) {
            task.changes = changes;
        }
        let run = run.clone();
        let (Some(task), Some(reviewer)) = (run.task(n), run.team.reviewer.as_ref()) else {
            return;
        };
        if task.state != TaskState::Reviewing {
            return;
        }
        let _ = std::fs::remove_file(files::handoff(&task.worktree, REVIEW_FILE));
        let result = std::fs::read_to_string(files::handoff(&task.worktree, RESULT_FILE))
            .unwrap_or_default();
        let brief = prompts::review_brief(&run, task, &result);
        if let Err(error) = files::write(&files::handoff(&task.worktree, REVIEW_BRIEF), &brief) {
            self.note(run_id, error);
            return;
        }
        let message = prompts::reviewer_launch();
        if task.rounds > 0 && self.send_to_seat(run_id, Seat::Reviewer(n), &message, ctx) {
            return;
        }
        let title = format!("Review {n} · {}", reviewer.id);
        self.open_seat(
            &run,
            Seat::Reviewer(n),
            reviewer,
            task.worktree.clone(),
            title,
            message,
            ctx,
        );
    }

    fn send_changes(
        &mut self,
        run: &Run,
        n: usize,
        note: Option<String>,
        ctx: &mut ModelContext<Self>,
    ) {
        let Some(task) = run.task(n) else {
            return;
        };
        let review_path = files::handoff(&task.worktree, REVIEW_FILE);
        if let Some(note) = &note
            && let Err(error) = files::write(&review_path, &prompts::user_review(note))
        {
            self.note(&run.id, error);
            return;
        }
        let review_text = std::fs::read_to_string(&review_path).unwrap_or_default();
        let body = match engine::parse_verdict(&review_text) {
            Some(engine::Verdict::Changes(body)) | Some(engine::Verdict::Approved(body)) => body,
            None => review_text,
        };
        let feedback = prompts::feedback(&body, note.is_some());
        if let Err(error) = files::write(&files::handoff(&task.worktree, FEEDBACK_FILE), &feedback)
        {
            self.note(&run.id, error);
        }
        let archive = files::task_archive(run, n);
        files::archive(
            &files::handoff(&task.worktree, RESULT_FILE),
            &archive,
            "result",
        );
        files::archive(&review_path, &archive, "review");
        let message = prompts::changes_message();
        if !self.send_to_seat(&run.id, Seat::Worker(n), &message, ctx) {
            let title = format!("Part {n} · {}", task.worker.id);
            self.open_seat(
                run,
                Seat::Worker(n),
                &task.worker,
                task.worktree.clone(),
                title,
                format!("{} {message}", prompts::worker_launch()),
                ctx,
            );
        }
    }

    fn workspace(
        &self,
        run_id: &str,
        ctx: &AppContext,
    ) -> Option<hiveui::ViewHandle<crate::workspace::Workspace>> {
        let registry = WorkspaceRegistry::as_ref(ctx);
        if let Some(window) = self.windows.get(run_id)
            && let Some(workspace) = registry.get(*window, ctx)
        {
            return Some(workspace);
        }
        let mut all = registry.all_workspaces(ctx);
        all.sort_by_key(|(window, _)| *window);
        all.into_iter().next().map(|(_, workspace)| workspace)
    }

    fn port_base(&mut self) -> Option<u16> {
        let base = launch::pick_port_blocks(64, launch::port_is_free)
            .into_iter()
            .find(|base| !self.used_ports.contains(base))?;
        self.used_ports.insert(base);
        Some(base)
    }

    #[allow(clippy::too_many_arguments)]
    fn open_seat(
        &mut self,
        run: &Run,
        seat: Seat,
        agent: &AgentDef,
        cwd: PathBuf,
        title: String,
        prompt: String,
        ctx: &mut ModelContext<Self>,
    ) {
        let Some(workspace) = self.workspace(&run.id, ctx) else {
            self.note(
                &run.id,
                "No Hive window is open to start the agent in".to_owned(),
            );
            return;
        };
        let agent = LaunchAgent(agent.clone());
        let branch = match seat {
            Seat::Lead => run.integration.as_ref().map(|i| i.branch.clone()),
            Seat::Worker(n) | Seat::Reviewer(n) => run.task(n).map(|t| t.branch.clone()),
        };
        let slot = LaunchSlot {
            command: agent.command(&prompt),
            agent,
            branch,
            cwd,
            title,
        };
        let port_base = match seat {
            Seat::Worker(_) => self.port_base(),
            _ => None,
        };
        let in_background =
            seat != Seat::Lead || run.status != hive_orchestrator::RunStatus::Planning;
        let terminal = workspace.update(ctx, |workspace, ctx| {
            workspace.open_agent_seat(slot, port_base, in_background, ctx)
        });
        match terminal {
            Some(terminal) => {
                self.seats.insert((run.id.clone(), seat), terminal);
            }
            None => self.note(&run.id, "Couldn't open a tab for the agent".to_owned()),
        }
    }

    fn send_bytes(
        &self,
        run_id: &str,
        seat: Seat,
        bytes: Vec<u8>,
        ctx: &mut ModelContext<Self>,
    ) -> bool {
        let Some(terminal) = self.seat(run_id, seat) else {
            return false;
        };
        for (_, workspace) in WorkspaceRegistry::as_ref(ctx).all_workspaces(ctx) {
            let sent = workspace.update(ctx, |workspace, ctx| {
                workspace.send_input_to_terminal_view(terminal, bytes.clone(), ctx)
            });
            if sent {
                return true;
            }
        }
        false
    }

    fn send_to_seat(
        &mut self,
        run_id: &str,
        seat: Seat,
        text: &str,
        ctx: &mut ModelContext<Self>,
    ) -> bool {
        let alive = self.seat(run_id, seat).is_some_and(|terminal| {
            crate::terminal::cli_agent_sessions::CLIAgentSessionsModel::as_ref(ctx)
                .session(terminal)
                .is_some()
        });
        if !alive {
            self.seats.remove(&(run_id.to_owned(), seat));
            return false;
        }
        let mut bytes = text.replace(['\r', '\n'], " ").into_bytes();
        bytes.push(ENTER);
        self.send_bytes(run_id, seat, bytes, ctx)
    }

    fn interrupt(&mut self, run_id: &str, seat: Seat, ctx: &mut ModelContext<Self>) {
        self.send_bytes(run_id, seat, vec![CTRL_C, CTRL_C], ctx);
        self.seats.remove(&(run_id.to_owned(), seat));
    }

    fn refresh_tokens(&mut self, ctx: &mut ModelContext<Self>) {
        let now = Instant::now();
        let due: Vec<Run> = self
            .runs
            .iter()
            .filter(|run| run.is_active() || (run.tokens.is_empty() && run.finished_at.is_some()))
            .filter(|run| {
                self.tokens_at
                    .get(&run.id)
                    .is_none_or(|at| now.duration_since(*at) >= TOKENS_EVERY)
            })
            .cloned()
            .collect();
        for run in due {
            self.tokens_at.insert(run.id.clone(), now);
            let id = run.id.clone();
            ctx.spawn(async move { run_tokens(&run) }, move |me, totals, ctx| {
                if let Some(run) = me.run_mut(&id)
                    && run.tokens != totals
                {
                    run.tokens = totals;
                    me.persist();
                    ctx.emit(OrchestratorEvent::Changed);
                }
            });
        }
    }
}

pub fn run_tokens(run: &Run) -> BTreeMap<String, Tokens> {
    let mut places: Vec<(&AgentDef, &Path)> = Vec::new();
    if let Some(integration) = &run.integration {
        places.push((&run.team.lead, &integration.worktree));
    }
    for task in &run.tasks {
        places.push((&task.worker, &task.worktree));
        if let Some(reviewer) = &run.team.reviewer {
            places.push((reviewer, &task.worktree));
        }
    }
    let until = run.finished_at.unwrap_or_else(now_secs);
    let mut seen: HashSet<(String, PathBuf)> = HashSet::new();
    let mut totals: BTreeMap<String, Tokens> = BTreeMap::new();
    for (agent, cwd) in places {
        if !seen.insert((agent.command.clone(), cwd.to_path_buf())) {
            continue;
        }
        let used = tokens::agent_tokens(&agent.command, cwd, run.created_at, until);
        if !used.is_empty() {
            let entry = totals.entry(agent.name.clone()).or_default();
            *entry = entry.plus(&used);
        }
    }
    totals
}

impl Entity for Orchestrator {
    type Event = OrchestratorEvent;
}

impl SingletonEntity for Orchestrator {}

#[cfg(feature = "local_fs")]
mod ops {
    use std::path::{Path, PathBuf};

    use hive_orchestrator::engine::MergeOutcome;
    use hive_orchestrator::files::{self, LEAD_BRIEF, TASK_FILE};
    use hive_orchestrator::run::{Changes, Integration};
    use hive_orchestrator::{Run, Task, TaskState, prompts};
    use hive_util::git::run_git_command;

    use crate::agents::launch;

    async fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
        run_git_command(dir, args).await.map_err(|e| e.to_string())
    }

    pub async fn resolve_commit(repo: &Path, base: &str) -> Result<String, String> {
        crate::agents::review::ops::resolve_commit(repo, base).await
    }

    pub async fn git_common_dir(repo: &Path) -> Result<PathBuf, String> {
        let out = git(
            repo,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )
        .await?;
        let path = PathBuf::from(out.trim());
        if path.as_os_str().is_empty() {
            return Err(format!("{} is not a git repository", repo.display()));
        }
        Ok(path)
    }

    pub async fn prepare_team(
        run: &Run,
        branch: String,
        path: PathBuf,
    ) -> Result<Integration, String> {
        if !path.exists() {
            launch::create_worktree(&run.repo, &run.base_sha, &branch, &path).await?;
            launch::copy_env_files(&run.repo, &path);
        }
        files::write(
            &files::handoff(&path, LEAD_BRIEF),
            &prompts::lead_brief(run),
        )?;
        Ok(Integration {
            branch,
            worktree: path,
        })
    }

    pub async fn prepare_task(run: &Run, n: usize) -> Result<(), String> {
        let task = run.task(n).ok_or("Unknown part")?;
        if !task.worktree.exists() {
            launch::create_worktree(&run.repo, &run.base_sha, &task.branch, &task.worktree).await?;
            launch::copy_env_files(&run.repo, &task.worktree);
        }
        files::write(
            &files::handoff(&task.worktree, TASK_FILE),
            &prompts::task_brief(run, task),
        )
    }

    pub async fn commit_all(dir: &Path, message: &str) -> Result<(), String> {
        let pending = git(dir, &["status", "--porcelain"]).await?;
        if pending.trim().is_empty() {
            return Ok(());
        }
        git(dir, &["add", "-A"]).await?;
        git(dir, &["commit", "--quiet", "-m", message])
            .await
            .map(|_| ())
    }

    pub async fn changes(dir: &Path, base_sha: &str) -> Option<Changes> {
        let changes = crate::agents::review::ops::agent_changes(dir, base_sha)
            .await
            .ok()?;
        Some(Changes {
            files: changes.file_count(),
            insertions: changes.insertions(),
            deletions: changes.deletions(),
        })
    }

    async fn merge_in_progress(dir: &Path) -> bool {
        git(dir, &["rev-parse", "-q", "--verify", "MERGE_HEAD"])
            .await
            .is_ok_and(|out| !out.trim().is_empty())
    }

    async fn is_merged(dir: &Path, branch: &str) -> bool {
        git(dir, &["merge-base", "--is-ancestor", branch, "HEAD"])
            .await
            .is_ok()
    }

    pub async fn merge(integration: &Path, task: &Task) -> MergeOutcome {
        let message = format!("Part {}: {}", task.n, task.title);
        if task.worktree.exists()
            && let Err(error) = commit_all(&task.worktree, &message).await
        {
            return MergeOutcome::Failed(format!("couldn't commit the part: {error}"));
        }
        if is_merged(integration, &task.branch).await {
            return MergeOutcome::Merged;
        }
        let merge_message = format!("Merge part {}: {}", task.n, task.title);
        let merged = git(
            integration,
            &[
                "merge",
                "--no-ff",
                "--no-edit",
                "-m",
                merge_message.as_str(),
                task.branch.as_str(),
            ],
        )
        .await;
        if merge_in_progress(integration).await {
            return MergeOutcome::Conflict;
        }
        match merged {
            Ok(_) if is_merged(integration, &task.branch).await => MergeOutcome::Merged,
            Ok(_) => MergeOutcome::Conflict,
            Err(error) => MergeOutcome::Failed(error),
        }
    }

    pub async fn check_merge(integration: &Path, branch: &str) -> MergeOutcome {
        if merge_in_progress(integration).await {
            return MergeOutcome::Conflict;
        }
        let unmerged = git(integration, &["diff", "--name-only", "--diff-filter=U"])
            .await
            .unwrap_or_default();
        if !unmerged.trim().is_empty() {
            return MergeOutcome::Conflict;
        }
        if is_merged(integration, branch).await {
            MergeOutcome::Merged
        } else {
            MergeOutcome::Conflict
        }
    }

    pub async fn clean_up(run: &Run) -> Result<usize, String> {
        let mut removed = 0;
        for task in &run.tasks {
            if task.worktree.exists() {
                let path = task.worktree.to_string_lossy();
                git(&run.repo, &["worktree", "remove", "--force", path.as_ref()]).await?;
                removed += 1;
            }
            if task.state == TaskState::Merged
                || matches!(task.state, TaskState::Failed(_) | TaskState::Stopped)
            {
                let branch_ref = format!("refs/heads/{}", task.branch);
                if git(&run.repo, &["show-ref", "--verify", "--quiet", &branch_ref])
                    .await
                    .is_ok()
                {
                    git(&run.repo, &["branch", "-D", task.branch.as_str()]).await?;
                }
            }
        }
        Ok(removed)
    }
}

#[cfg(not(feature = "local_fs"))]
mod ops {
    use std::path::{Path, PathBuf};

    use hive_orchestrator::engine::MergeOutcome;
    use hive_orchestrator::run::{Changes, Integration};
    use hive_orchestrator::{Run, Task};

    const UNSUPPORTED: &str = "Agent teams need local file system support";

    pub async fn resolve_commit(_repo: &Path, _base: &str) -> Result<String, String> {
        Err(UNSUPPORTED.to_owned())
    }
    pub async fn git_common_dir(_repo: &Path) -> Result<PathBuf, String> {
        Err(UNSUPPORTED.to_owned())
    }
    pub async fn prepare_team(_run: &Run, _b: String, _p: PathBuf) -> Result<Integration, String> {
        Err(UNSUPPORTED.to_owned())
    }
    pub async fn prepare_task(_run: &Run, _n: usize) -> Result<(), String> {
        Err(UNSUPPORTED.to_owned())
    }
    pub async fn commit_all(_dir: &Path, _message: &str) -> Result<(), String> {
        Err(UNSUPPORTED.to_owned())
    }
    pub async fn changes(_dir: &Path, _base_sha: &str) -> Option<Changes> {
        None
    }
    pub async fn merge(_integration: &Path, _task: &Task) -> MergeOutcome {
        MergeOutcome::Failed(UNSUPPORTED.to_owned())
    }
    pub async fn check_merge(_integration: &Path, _branch: &str) -> MergeOutcome {
        MergeOutcome::Failed(UNSUPPORTED.to_owned())
    }
    pub async fn clean_up(_run: &Run) -> Result<usize, String> {
        Err(UNSUPPORTED.to_owned())
    }
}

#[cfg(test)]
#[path = "orchestrator_tests.rs"]
mod tests;
