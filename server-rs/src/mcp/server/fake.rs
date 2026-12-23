//! A made-up Atrium for the tests of the MCP tools: what it holds is set by the test, what a tool does to it is written in
//! `done`. Fixtures take the fields that matter to a test and fill in the others.

use std::cell::{Cell, RefCell};

use futures_util::FutureExt;
use serde_json::{Value, json};
use shared::automation::teams::parse_team_input;
use shared::automation::triggers::{default_trigger, parse_trigger_input};
use shared::types::{
    AccountsBrowser, Agent, AgentRole, Dashboard, FollowMode, LaunchChoice, LibraryAgent, ListSections, ModInfo, ModSettings, PermissionDecision, Preferences, PullRequestLink,
    RunTune, SessionInfo, Team, TeamError, TeamRun, Trigger, TriggerAuthor, TriggerError, TriggerRun, TriggerRunOutcome, TuneChange, WorkerCli, WorkerInfo,
};

use super::*;
use crate::base::json::Json;
use crate::settings::preferences::default_preferences;

fn with(mut base: Value, fields: Value) -> Value {
    for (key, value) in fields.as_object().cloned().unwrap_or_default() {
        base[key] = value;
    }
    base
}

fn built<T: serde::de::DeserializeOwned>(base: Value, fields: Value) -> T {
    serde_json::from_value(with(base, fields)).unwrap()
}

pub fn session(fields: Value) -> SessionInfo {
    built(
        json!({
            "id": "s1", "name": "Alpha", "cwd": "/work/app", "model": "", "activeModel": "", "permissionMode": "auto", "state": "wait", "stateSince": 0,
            "createdAt": 0, "turns": 0, "permissions": [], "subagents": [], "command": "", "lastMessage": "", "turnFailed": false, "resumable": false, "lastSeq": 0,
        }),
        fields,
    )
}

pub fn trigger(fields: Value) -> Trigger {
    let input = json!(shared::automation::triggers::default_trigger());
    built(with(input, json!({ "id": "t1", "token": "made-up", "createdAt": 0 })), fields)
}

pub fn team(fields: Value) -> Team {
    built(
        json!({ "id": "p1", "name": "App", "note": "", "cwd": "/work/app", "permissionMode": "auto", "lead": { "name": "Nora", "prompt": "", "model": "", "effort": "" }, "members": [], "createdAt": 0 }),
        fields,
    )
}

pub fn run(fields: Value) -> TeamRun {
    built(json!({ "id": "run1", "teamId": "p1", "teamName": "App", "at": 0, "task": "", "members": [] }), fields)
}

/// A pipeline launched: its id, the task, the account, the choices and whether a run made it.
pub type Launch = (String, String, Option<String>, Vec<LaunchChoice>, bool);

pub struct FakeApi {
    pub sessions: RefCell<Vec<SessionInfo>>,
    pub triggers: RefCell<Vec<Trigger>>,
    pub teams: RefCell<Vec<Team>>,
    pub accounts: RefCell<Accounts>,
    pub bots: RefCell<Vec<Bot>>,
    pub workers: RefCell<Vec<WorkerCli>>,
    pub preferences: RefCell<Preferences>,
    pub places: Cell<Places>,
    /// what the tools did, a line each
    pub done: RefCell<Vec<String>>,
    pub agents: RefCell<Vec<LibraryAgent>>,
    pub team_runs: RefCell<Vec<TeamRun>>,
    /// what each change of a trigger replaced, and who made it (the id, the author, the prompt before)
    pub history: RefCell<Vec<(String, TriggerAuthor, String)>>,
    pub deleted: RefCell<Vec<(Trigger, TriggerAuthor)>>,
    /// who saved each trigger, new ones included
    pub authors: RefCell<Vec<TriggerAuthor>>,
    pub runs: RefCell<Vec<(String, RunTune)>>,
    pub run_outcome: RefCell<TriggerRunOutcome>,
    /// every pipeline as a tool gave it to be saved
    pub saved_teams: RefCell<Vec<Value>>,
    /// whether a saved pipeline replaces those there are
    pub keeps_teams: Cell<bool>,
    pub launches: RefCell<Vec<Launch>>,
    /// the run a session is in and who it is there
    pub member_of: RefCell<Option<(TeamRun, String)>>,
    pub said: RefCell<Result<TeamSaid, TeamGone>>,
    pub send_back: Cell<Option<SendBackRefusal>>,
}

impl Default for FakeApi {
    fn default() -> Self {
        Self {
            sessions: RefCell::new(vec![session(json!({}))]),
            triggers: RefCell::default(),
            teams: RefCell::default(),
            accounts: RefCell::default(),
            bots: RefCell::new(vec![Bot { id: "bot00001".into(), name: "Work".into(), username: Some("work_team_bot".into()) }]),
            workers: RefCell::default(),
            preferences: RefCell::new(default_preferences("/home/ada")),
            places: Cell::new(Places { max: 12, for_runs: 9, live: 1, set_by: "settings" }),
            done: RefCell::default(),
            agents: RefCell::default(),
            team_runs: RefCell::default(),
            history: RefCell::default(),
            deleted: RefCell::default(),
            authors: RefCell::default(),
            runs: RefCell::default(),
            run_outcome: RefCell::new(TriggerRunOutcome::Started),
            saved_teams: RefCell::default(),
            keeps_teams: Cell::new(false),
            launches: RefCell::default(),
            member_of: RefCell::default(),
            said: RefCell::new(Err(TeamGone::NotInTeam)),
            send_back: Cell::default(),
        }
    }
}

impl FakeApi {
    fn did(&self, line: String) {
        self.done.borrow_mut().push(line);
    }

    fn known(&self, session_id: &str) -> Result<(), String> {
        self.sessions.borrow().iter().any(|session| session.id == session_id).then_some(()).ok_or_else(|| format!("No session {session_id}"))
    }
}

fn ready<'a, T: 'a>(value: Result<T, String>) -> ApiFuture<'a, T> {
    async move { value }.boxed_local()
}

fn unused<'a, T: 'a>() -> ApiFuture<'a, T> {
    ready(Err("not in the made-up Atrium".into()))
}

impl OpenSpaceApi for FakeApi {
    fn triggers(&self) -> Vec<Trigger> {
        self.triggers.borrow().clone()
    }
    fn last_runs(&self) -> Vec<TriggerRun> {
        Vec::new()
    }
    fn save_trigger<'a>(&'a self, id: Option<&'a str>, raw: Json, by: TriggerAuthor) -> ApiFuture<'a, Result<Trigger, TriggerError>> {
        let raw = Value::Object(raw);
        self.did(format!("save trigger {} {raw}", id.unwrap_or("new")));
        let before = id.and_then(|id| self.triggers.borrow().iter().find(|each| each.id == id).cloned());
        let base = before.as_ref().map_or_else(default_trigger, |before| before.input.clone());
        let input = match parse_trigger_input(&raw, &base) {
            Ok(input) => input,
            Err(error) => return ready(Ok(Err(error))),
        };
        let mut saved = trigger(json!({ "id": id.unwrap_or("abcdef1234"), "token": "secret-token-".repeat(4), "createdAt": 1 }));
        saved.input = input;
        self.authors.borrow_mut().push(by.clone());
        if let Some(before) = before {
            self.history.borrow_mut().push((saved.id.clone(), by, before.input.prompt));
        }
        let mut triggers = self.triggers.borrow_mut();
        triggers.retain(|each| each.id != saved.id);
        triggers.push(saved.clone());
        ready(Ok(Ok(saved)))
    }
    fn run_trigger<'a>(&'a self, id: &'a str, tune: RunTune) -> ApiFuture<'a, TriggerRun> {
        self.did(format!("run {id}"));
        self.runs.borrow_mut().push((id.to_owned(), tune));
        let outcome = self.run_outcome.borrow().clone();
        ready(Ok(built(json!({ "id": "run00001", "triggerId": id, "at": 1, "source": "agent", "outcome": outcome, "sessionId": "s2" }), json!({}))))
    }
    fn delete_trigger<'a>(&'a self, id: &'a str, by: TriggerAuthor) -> ApiFuture<'a, bool> {
        self.did(format!("delete trigger {id}"));
        let mut triggers = self.triggers.borrow_mut();
        let Some(at) = triggers.iter().position(|each| each.id == id) else { return ready(Ok(false)) };
        self.deleted.borrow_mut().push((triggers.remove(at), by));
        ready(Ok(true))
    }
    fn trigger_has_keys(&self, id: &str) -> bool {
        id == "keyed00001"
    }
    fn start_session(&self, options: StartOptions) -> ApiFuture<'_, SessionInfo> {
        self.did(format!("start {}", options.cwd));
        ready(Ok(session(json!({ "id": "s9", "cwd": options.cwd }))))
    }
    fn accounts(&self) -> Accounts {
        self.accounts.borrow().clone()
    }
    fn session_agents(&self) -> Vec<SessionAgent> {
        Vec::new()
    }
    fn claude_models(&self) -> Vec<String> {
        vec!["default".into(), "opus".into(), "sonnet".into()]
    }
    fn set_account(&self, session_id: &str, account: &str) -> Result<bool, String> {
        self.known(session_id)?;
        self.did(format!("account {session_id} {account}"));
        Ok(true)
    }
    fn agents(&self) -> Vec<LibraryAgent> {
        self.agents.borrow().clone()
    }
    fn create_agent(&self, fields: Agent) -> ApiFuture<'_, Option<LibraryAgent>> {
        self.did(format!("create agent {}", fields.name));
        let id = format!("a{}", self.agents.borrow().len() + 1);
        let made = LibraryAgent { agent: Agent { id, ..fields }, preset: false, modified: false };
        self.agents.borrow_mut().push(made.clone());
        ready(Ok(Some(made)))
    }
    fn roles<'a>(&'a self, cwd: &'a str) -> ApiFuture<'a, Vec<AgentRole>> {
        self.did(format!("roles {cwd}"));
        ready(Ok(vec![AgentRole { name: "home-automation".into(), description: "Runs the house.".into(), model: String::new() }]))
    }
    fn settings(&self) -> Preferences {
        self.preferences.borrow().clone()
    }
    fn places(&self) -> Places {
        self.places.get()
    }
    fn place_for_run(&self) -> bool {
        true
    }
    fn change_settings(&self, changes: Json) -> ApiFuture<'_, ()> {
        self.did(format!("settings {}", Value::Object(changes)));
        ready(Ok(()))
    }
    fn caller_folder(&self, caller: &Caller) -> Option<String> {
        matches!(caller, Caller::Session(id) if id == "s1").then(|| "/work/app".into())
    }
    fn sessions(&self) -> Vec<SessionInfo> {
        self.sessions.borrow().clone()
    }
    fn address(&self, _session_id: &str) -> Option<String> {
        None
    }
    fn last_words(&self, _session_id: &str) -> String {
        String::new()
    }
    fn send(&self, session_id: &str, text: &str, _caller: &Caller) -> Result<(), String> {
        self.known(session_id)?;
        self.did(format!("send {session_id} {text}"));
        Ok(())
    }
    fn answer(&self, session_id: &str, request_id: &str, decision: PermissionDecision) -> Result<(), String> {
        self.did(format!("answer {session_id} {request_id} {}", decision.as_str()));
        Ok(())
    }
    fn reply(&self, session_id: &str, request_id: &str, answers: Json) -> Result<(), String> {
        self.did(format!("reply {session_id} {request_id} {}", Value::Object(answers)));
        Ok(())
    }
    fn interrupt(&self, session_id: &str) -> Result<(), String> {
        self.did(format!("stop {session_id}"));
        Ok(())
    }
    fn rest<'a>(&'a self, session_id: &'a str) -> ApiFuture<'a, ()> {
        self.did(format!("rest {session_id}"));
        ready(Ok(()))
    }
    fn remote(&self, session_id: &str, enabled: bool) -> Result<(), String> {
        self.did(format!("remote {session_id} {enabled}"));
        Ok(())
    }
    fn rename(&self, session_id: &str, name: &str) -> Result<(), String> {
        self.did(format!("rename {session_id} {name}"));
        Ok(())
    }
    fn set_tags(&self, session_id: &str, tags: &[String]) -> Result<(), String> {
        self.did(format!("tags {session_id} {}", tags.join("|")));
        Ok(())
    }
    fn dismiss_suggested_tag(&self, session_id: &str) -> Result<(), String> {
        self.did(format!("dismiss {session_id}"));
        Ok(())
    }
    fn rename_tag<'a>(&'a self, from: &'a str, to: &'a str) -> ApiFuture<'a, ()> {
        self.did(format!("retag {from} {to}"));
        ready(Ok(()))
    }
    fn tune<'a>(&'a self, session_id: &'a str, change: TuneChange) -> ApiFuture<'a, ()> {
        self.did(format!("tune {session_id} {}", json!(change)));
        ready(Ok(()))
    }
    fn duplicate<'a>(&'a self, session_id: &'a str) -> ApiFuture<'a, SessionInfo> {
        self.did(format!("duplicate {session_id}"));
        ready(Ok(session(json!({ "id": "s10", "name": "Copy" }))))
    }
    fn set_pending(&self, session_id: &str, items: &[Value]) -> Result<Vec<String>, String> {
        self.did(format!("pending {session_id} {}", json!(items)));
        Ok(Vec::new())
    }
    fn finish(&self, session_id: &str, quiet: bool) {
        self.did(format!("finish {session_id} {quiet}"));
    }
    fn switch_browser(&self, session_id: &str, browser: AccountsBrowser) -> Result<BrowserSwitch, String> {
        self.did(format!("browser {session_id} {}", browser.as_str()));
        Ok(BrowserSwitch::Switching)
    }
    fn keep_site<'a>(&'a self, site: &'a str) -> ApiFuture<'a, ()> {
        self.did(format!("keep {site}"));
        ready(Ok(()))
    }
    fn bots(&self) -> Vec<Bot> {
        self.bots.borrow().clone()
    }
    fn mods(&self) -> Vec<ModInfo> {
        Vec::new()
    }
    fn create_mod<'a>(&'a self, request: &'a str, _by_session: bool, _from_run: bool) -> ApiFuture<'a, CreatedMod> {
        self.did(format!("mod {request}"));
        unused()
    }
    fn mod_guide(&self) -> String {
        "# the rules".into()
    }
    fn edit_mod<'a>(&'a self, id: &'a str, request: &'a str, _from_run: bool) -> ApiFuture<'a, Option<String>> {
        self.did(format!("change {id} {request}"));
        ready(Ok(Some("s9".into())))
    }
    fn save_dashboards(&self, dashboards: Vec<Dashboard>) -> ApiFuture<'_, ()> {
        self.preferences.borrow_mut().dashboards = Some(dashboards);
        ready(Ok(()))
    }
    fn save_list_sections(&self, sections: ListSections) -> ApiFuture<'_, ()> {
        self.preferences.borrow_mut().list_sections = Some(sections);
        ready(Ok(()))
    }
    fn configure_mod<'a>(&'a self, id: &'a str, settings: ModSettings) -> ApiFuture<'a, ()> {
        self.did(format!("configure {id} {}", json!(settings)));
        ready(Ok(()))
    }
    fn delete_mod<'a>(&'a self, id: &'a str) -> ApiFuture<'a, bool> {
        self.did(format!("delete mod {id}"));
        ready(Ok(false))
    }
    fn send_file<'a>(&'a self, bot_id: &'a str, file: &'a str, _caption: &'a str) -> ApiFuture<'a, ()> {
        self.did(format!("file {bot_id} {file}"));
        ready(Ok(()))
    }
    fn set_bot_model(&self, bot_id: &str, model: &str) {
        self.did(format!("model {bot_id} {model}"));
    }
    fn notify<'a>(&'a self, bot_id: &'a str, session_id: Option<&'a str>, text: &'a str) -> ApiFuture<'a, ()> {
        self.did(format!("notify {bot_id} {} {text}", session_id.unwrap_or("-")));
        ready(Ok(()))
    }
    fn follow(&self, bot_id: &str, session_id: &str, mode: FollowMode) {
        self.did(format!("follow {bot_id} {session_id} {}", mode.as_str()));
    }
    fn link_pull_request<'a>(&'a self, session_id: &'a str, asked: PullRequestAsked, watch: bool) -> ApiFuture<'a, PullRequestLink> {
        self.did(format!("link {session_id} {asked:?} {watch}"));
        unused()
    }
    fn watch_pull_request(&self, session_id: &str, url: &str, watched: bool) -> Option<PullRequestLink> {
        self.did(format!("watch {session_id} {url} {watched}"));
        None
    }
    fn workers_available(&self) -> Vec<WorkerCli> {
        self.workers.borrow().clone()
    }
    fn image_workers(&self) -> Vec<WorkerCli> {
        self.workers.borrow().iter().filter(|cli| ["opencode", "gemini", "codex"].contains(&cli.as_str())).cloned().collect()
    }
    fn delegate(&self, session_id: &str, request: DelegateRequest) -> Result<Delegated, String> {
        self.did(format!("delegate {session_id} {} {}", request.worker, request.task));
        Ok(Delegated { id: "w1".into(), name: "Bob".into() })
    }
    fn list_workers(&self, _session_id: &str) -> Vec<WorkerInfo> {
        Vec::new()
    }
    fn stop_worker(&self, _session_id: &str, id: &str) -> bool {
        id == "w1"
    }
    fn teams(&self) -> Vec<Team> {
        self.teams.borrow().clone()
    }
    fn team_runs(&self) -> Vec<TeamRun> {
        self.team_runs.borrow().clone()
    }
    fn save_team<'a>(&'a self, id: Option<&'a str>, raw: Json) -> ApiFuture<'a, Result<Team, TeamError>> {
        let raw = Value::Object(raw);
        self.did(format!("save team {} {raw}", id.unwrap_or("new")));
        self.saved_teams.borrow_mut().push(raw.clone());
        let input = match parse_team_input(&raw) {
            Ok(input) => input,
            Err(error) => return ready(Ok(Err(error))),
        };
        let mut saved = team(json!({ "id": id.unwrap_or("abcdefgh12"), "createdAt": 1 }));
        saved.input = input;
        if self.keeps_teams.get() {
            *self.teams.borrow_mut() = vec![saved.clone()];
        }
        ready(Ok(Ok(saved)))
    }
    fn launch_team<'a>(&'a self, id: &'a str, task: &'a str, account: Option<&'a str>, choices: Vec<LaunchChoice>, auto: bool) -> ApiFuture<'a, TeamRun> {
        self.did(format!("launch {id} {task}"));
        self.launches.borrow_mut().push((id.to_owned(), task.to_owned(), account.map(str::to_owned), choices, auto));
        ready(Ok(run(json!({ "id": "run00001", "teamId": id, "task": task, "leadSessionId": "s7" }))))
    }
    fn team_of(&self, _session_id: &str) -> Option<(TeamRun, String)> {
        self.member_of.borrow().clone()
    }
    fn team_status(&self, _run_id: &str) -> Value {
        Value::Null
    }
    fn start_teammate<'a>(&'a self, run_id: &'a str, member_id: &'a str) -> ApiFuture<'a, bool> {
        self.did(format!("start teammate {run_id} {member_id}"));
        ready(Ok(true))
    }
    fn team_say<'a>(&'a self, session_id: &'a str, text: &'a str, news: bool) -> ApiFuture<'a, Result<TeamSaid, TeamGone>> {
        self.did(format!("say {session_id} {news} {text}"));
        ready(Ok(self.said.borrow().clone()))
    }
    fn team_send_back<'a>(&'a self, run_id: &'a str, member_id: &'a str, note: &'a str, from: &'a str) -> ApiFuture<'a, Result<(), SendBackRefusal>> {
        self.did(format!("send back {run_id} {member_id} {from} {note}"));
        ready(Ok(self.send_back.get().map_or(Ok(()), Err)))
    }
    fn tag_team_run<'a>(&'a self, run_id: &'a str, tags: Vec<String>) -> ApiFuture<'a, ()> {
        self.did(format!("tag run {run_id} {}", tags.join("|")));
        ready(Ok(()))
    }
    fn stop_team_run<'a>(&'a self, run_id: &'a str) -> ApiFuture<'a, ()> {
        self.did(format!("stop run {run_id}"));
        ready(Ok(()))
    }
    fn halt_team_run<'a>(&'a self, run_id: &'a str) -> ApiFuture<'a, bool> {
        self.did(format!("halt run {run_id}"));
        ready(Ok(run_id == "run1"))
    }
    fn continue_team_run<'a>(&'a self, run_id: &'a str) -> ApiFuture<'a, bool> {
        self.did(format!("continue run {run_id}"));
        ready(Ok(false))
    }
    fn reopen_team_run<'a>(&'a self, run_id: &'a str) -> ApiFuture<'a, ()> {
        self.did(format!("reopen run {run_id}"));
        ready(Err("This run cannot reopen.".into()))
    }
    fn rename_team_run<'a>(&'a self, run_id: &'a str, name: &'a str) -> ApiFuture<'a, ()> {
        self.did(format!("rename run {run_id} {name}"));
        ready(Ok(()))
    }
    fn team_verdict<'a>(&'a self, session_id: &'a str, ok: bool, reason: &'a str) -> ApiFuture<'a, Result<(), VerdictRefusal>> {
        self.did(format!("verdict {session_id} {ok} {reason}"));
        ready(Ok(if session_id == "s1" { Ok(()) } else { Err(VerdictRefusal::Lead) }))
    }
}
