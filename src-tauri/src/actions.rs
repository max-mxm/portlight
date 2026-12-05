use crate::i18n::l;
use crate::tr;
use crate::{
    docker, lineage,
    model::{ProcessSummary, Service, StopResult},
    monitor::Target,
    process, project, scan,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// The listening process or container only.
    Service,
    /// The launcher (npm, turbo, nodemon…) and its descendants.
    Group,
    /// Every running container of the Compose project.
    Compose,
}

impl Scope {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "service" => Ok(Self::Service),
            "group" => Ok(Self::Group),
            "compose" => Ok(Self::Compose),
            _ => Err(l("Unknown stop type", "Type d’arrêt inconnu").into()),
        }
    }
}

fn alive(table: &HashMap<u32, process::ProcessEntry>, pid: u32, identity: &str) -> bool {
    table
        .get(&pid)
        .is_some_and(|p| p.identity == identity && !p.zombie)
}

fn summary(service: &Service) -> ProcessSummary {
    ProcessSummary {
        pid: service.pid,
        name: service.name.clone(),
        command: service.command.clone(),
        ports: service.ports.clone(),
        identity: service.identity.clone(),
    }
}

fn protected(service: &Service) -> String {
    service
        .reason
        .clone()
        .unwrap_or(l("Protected service", "Service protégé").into())
}

/// Result of a stop, with the services whose processes resisted it.
pub struct Stopped {
    pub result: StopResult,
    pub resisting: Vec<String>,
}

/// What a stop does, revalidated just before it runs: the processes to
/// signal, the containers to stop, and the ports that should be free after.
#[derive(Default)]
struct Plan {
    processes: Vec<ProcessSummary>,
    containers: BTreeSet<String>,
    ports: BTreeSet<u16>,
    /// Service id and its processes, to tell which services resisted.
    owners: Vec<(String, Vec<u32>)>,
}

impl Plan {
    fn is_empty(&self) -> bool {
        self.processes.is_empty() && self.containers.is_empty()
    }

    fn processes(&mut self, service: &Service, members: Vec<ProcessSummary>) {
        self.owners
            .push((service.id.clone(), members.iter().map(|m| m.pid).collect()));
        for member in members {
            if !self.processes.iter().any(|m| m.pid == member.pid) {
                self.processes.push(member);
            }
        }
    }

    /// The launcher and its descendants, recomputed and checked against the
    /// inventoried launcher.
    fn launch_group(
        &mut self,
        service: &Service,
        table: &HashMap<u32, process::ProcessEntry>,
    ) -> Result<(), String> {
        let group = current_launch_group(service, table)?;
        self.ports.extend(
            service
                .launch_group
                .iter()
                .flat_map(|m| m.ports.iter().copied()),
        );
        self.processes(service, group);
        Ok(())
    }

    /// Every running container of the service's Compose project, unchanged
    /// since the scan. False when the project no longer runs.
    fn compose(&mut self, service: &Service, inventory: &[Service]) -> Result<bool, String> {
        let Some(project) = service.compose_project.as_deref() else {
            return Err(l(
                "This container does not belong to a Compose project.",
                "Ce conteneur n’appartient pas à un projet Compose.",
            )
            .into());
        };
        self.ports.extend(
            inventory
                .iter()
                .filter(|s| s.compose_project.as_deref() == Some(project))
                .flat_map(|s| s.ports.iter().copied()),
        );
        let current = docker::compose_containers(project)?;
        if current.is_empty() {
            return Ok(false);
        }
        let names: Vec<&str> = current.iter().map(|(_, n)| n.as_str()).collect();
        if names != service.compose_containers {
            return Err(l(
                "The project’s containers have changed. Refresh the list.",
                "Les conteneurs du projet ont changé. Actualisez la liste.",
            )
            .into());
        }
        self.containers
            .extend(current.into_iter().map(|(id, _)| id));
        Ok(true)
    }

    /// Signals the processes, stops the containers, then checks what is left.
    fn execute(self, force: bool) -> Result<Outcome, String> {
        let survivors = if self.processes.is_empty() {
            vec![]
        } else {
            signal_all(&self.processes, force)?
        };
        let ids: Vec<&str> = self.containers.iter().map(String::as_str).collect();
        let containers_running = !ids.is_empty() && {
            docker::stop(&ids)?;
            !docker::running_since(&ids)?.is_empty()
        };
        Ok(Outcome {
            nothing: self.is_empty(),
            resisting: self
                .owners
                .into_iter()
                .filter(|(_, pids)| pids.iter().any(|p| survivors.contains(p)))
                .map(|(id, _)| id)
                .collect(),
            containers_running,
            remaining_ports: scan::listening_ports()?
                .intersection(&self.ports)
                .copied()
                .collect(),
        })
    }
}

struct Outcome {
    /// Nothing ran anymore: no signal, no `docker stop`.
    nothing: bool,
    resisting: Vec<String>,
    containers_running: bool,
    remaining_ports: Vec<u16>,
}

/// The sentences of one kind of stop, from the worst case to the best.
struct Wording {
    gone: &'static str,
    gone_ports: &'static str,
    resist: &'static str,
    containers: &'static str,
    ports: &'static str,
    done: &'static str,
}

impl Outcome {
    fn report(self, w: Wording) -> Stopped {
        let message = if self.nothing && self.remaining_ports.is_empty() {
            w.gone
        } else if self.nothing {
            w.gone_ports
        } else if !self.resisting.is_empty() {
            w.resist
        } else if self.containers_running {
            w.containers
        } else if !self.remaining_ports.is_empty() {
            w.ports
        } else {
            w.done
        };
        Stopped {
            result: StopResult {
                stopped: self.resisting.is_empty() && !self.containers_running,
                message: message.into(),
                remaining_ports: self.remaining_ports,
            },
            resisting: self.resisting,
        }
    }
}

impl Default for Wording {
    /// What every kind of stop says the same way.
    fn default() -> Self {
        Self {
            gone: l(
                "This service is no longer running. Its ports are free.",
                "Ce service ne tourne plus. Ses ports sont libérés.",
            ),
            gone_ports: l(
                "This service is no longer running, but another process uses its ports.",
                "Ce service ne tourne plus, mais ses ports sont utilisés par un autre processus.",
            ),
            resist: l(
                "Some processes resist the normal stop. You can force them to stop.",
                "Certains processus résistent à l’arrêt normal. Vous pouvez forcer leur arrêt.",
            ),
            containers: l(
                "Some containers are still running.",
                "Certains conteneurs tournent encore.",
            ),
            ports: l(
                "Stopped, but some ports are still in use.",
                "Arrêté, mais certains ports sont encore utilisés.",
            ),
            done: l(
                "Stopped. The ports are free.",
                "Arrêté. Les ports sont libérés.",
            ),
        }
    }
}

fn wording(scope: Scope) -> Wording {
    match scope {
        Scope::Service => Wording {
            resist: l(
                "The process resists the normal stop. You can force it to stop.",
                "Le processus résiste à l’arrêt normal. Vous pouvez forcer son arrêt.",
            ),
            containers: l(
                "The container is still running.",
                "Le conteneur tourne encore.",
            ),
            ports: l(
                "Service stopped, but a process still uses some of its ports.",
                "Service arrêté, mais un processus utilise encore certains de ses ports.",
            ),
            done: l(
                "Service stopped. Its ports are free.",
                "Service arrêté. Ses ports sont libérés.",
            ),
            ..Wording::default()
        },
        Scope::Group => Wording {
            ports: l(
                "Processes stopped, but some ports are still in use.",
                "Processus arrêtés, mais certains ports sont encore utilisés.",
            ),
            done: l(
                "The launcher and its processes are stopped. The ports are free.",
                "Le lanceur et ses processus sont arrêtés. Les ports sont libérés.",
            ),
            ..Wording::default()
        },
        Scope::Compose => Wording {
            containers: l(
                "Some containers of the project are still running.",
                "Certains conteneurs du projet tournent encore.",
            ),
            ports: l(
                "Compose project stopped, but some ports are still in use.",
                "Projet Compose arrêté, mais certains ports sont encore utilisés.",
            ),
            done: l(
                "Compose project stopped. Its ports are free.",
                "Projet Compose arrêté. Ses ports sont libérés.",
            ),
            ..Wording::default()
        },
    }
}

/// Stops an inventoried service. `inventory` is the snapshot the service
/// comes from; the target itself is revalidated (PID and start time, or
/// container ID and start time) without scanning the whole machine again.
pub fn stop(
    service: Service,
    inventory: &[Service],
    force: bool,
    scope: Scope,
) -> Result<StopResult, String> {
    if !service.stoppable {
        return Err(protected(&service));
    }
    if force && service.container_id.is_some() {
        return Err(l(
            "Force stop is not available for containers.",
            "L’arrêt forcé des conteneurs n’est pas proposé.",
        )
        .into());
    }
    let mut plan = Plan {
        ports: service.ports.iter().copied().collect(),
        ..Plan::default()
    };
    let table = process::table()?;
    let running = match &service.container_id {
        Some(id) => docker::running_since(&[id])?.get(id) == Some(&service.identity),
        None => alive(&table, service.pid, &service.identity),
    };
    if running {
        match (scope, &service.container_id) {
            (Scope::Service, Some(id)) => {
                plan.containers.insert(id.clone());
            }
            (Scope::Service, None) => plan.processes(&service, vec![summary(&service)]),
            (Scope::Group, _) => plan.launch_group(&service, &table)?,
            (Scope::Compose, _) => {
                plan.compose(&service, inventory)?;
            }
        }
    }
    Ok(plan.execute(force)?.report(wording(scope)).result)
}

/// Signals owned processes whose identity (PID + start time) is unchanged,
/// then waits up to two seconds for them to exit. Returns the survivors.
fn signal_all(members: &[ProcessSummary], force: bool) -> Result<Vec<u32>, String> {
    send_signals(members, force)?;
    wait_exit(members, Duration::from_secs(2))
}

/// Signals owned processes whose identity is unchanged, without waiting.
fn send_signals(members: &[ProcessSummary], force: bool) -> Result<(), String> {
    let uid = unsafe { libc::geteuid() };
    // Revalidate every member right before the signal.
    let table = process::table()?;
    for member in members {
        let owned = table.get(&member.pid).is_some_and(|p| p.uid == uid);
        if !owned || !alive(&table, member.pid, &member.identity) {
            return Err(l(
                "The process identity has changed. Refresh the list.",
                "L’identité du processus a changé. Actualisez la liste.",
            )
            .into());
        }
    }
    let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
    for member in members {
        // Only owned, previously inventoried development processes reach this call.
        if unsafe { libc::kill(member.pid as i32, signal) } != 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::ESRCH) {
                return Err(tr!("Stop refused: {error}", "Arrêt refusé : {error}"));
            }
        }
    }
    Ok(())
}

/// Waits up to `limit` for the members to exit. Returns the survivors.
fn wait_exit(members: &[ProcessSummary], limit: Duration) -> Result<Vec<u32>, String> {
    let deadline = Instant::now() + limit;
    loop {
        thread::sleep(Duration::from_millis(120));
        let table = process::table()?;
        let survivors: Vec<u32> = members
            .iter()
            .filter(|m| alive(&table, m.pid, &m.identity))
            .map(|m| m.pid)
            .collect();
        if survivors.is_empty() || Instant::now() >= deadline {
            return Ok(survivors);
        }
    }
}

/// The launcher and its descendants, recomputed from the current process
/// table and checked against the inventoried launcher.
fn current_launch_group(
    service: &Service,
    table: &HashMap<u32, process::ProcessEntry>,
) -> Result<Vec<ProcessSummary>, String> {
    let Some(shown) = service.launch_group.first() else {
        return Err(l(
            "This service has no launcher that can be stopped safely.",
            "Ce service n’a pas de lanceur qui peut être arrêté sans risque.",
        )
        .into());
    };
    let uid = unsafe { libc::geteuid() };
    let group = lineage::launch_group(
        table,
        service.pid,
        uid,
        std::process::id(),
        &BTreeMap::new(),
    );
    if group
        .first()
        .is_none_or(|root| root.pid != shown.pid || root.identity != shown.identity)
    {
        return Err(l(
            "The launcher of this service has changed. Refresh the list.",
            "Le lanceur de ce service a changé. Actualisez la liste.",
        )
        .into());
    }
    Ok(group)
}

/// Stops the services of a project group at once, each as far as it safely
/// goes: a process with its launcher when it has one, a container with its
/// whole Compose project. Everything is revalidated before the first signal;
/// `force` only applies to processes, containers are always stopped normally.
pub fn stop_many(
    services: &[Service],
    inventory: &[Service],
    force: bool,
) -> Result<Stopped, String> {
    if let Some(service) = services.iter().find(|s| !s.stoppable) {
        return Err(protected(service));
    }
    let table = process::table()?;
    let ids: Vec<&str> = services
        .iter()
        .filter_map(|s| s.container_id.as_deref())
        .collect();
    let running = if ids.is_empty() {
        HashMap::new()
    } else {
        docker::running_since(&ids)?
    };
    let mut plan = Plan::default();
    let mut projects: BTreeSet<&str> = BTreeSet::new();
    for service in services {
        plan.ports.extend(service.ports.iter().copied());
        match &service.container_id {
            None if !alive(&table, service.pid, &service.identity) => {}
            None if service.launch_group.is_empty() => {
                plan.processes(service, vec![summary(service)])
            }
            None => plan.launch_group(service, &table)?,
            Some(_) if service.compose_project.is_some() => {
                // One pass per project, already stopped since the scan or not.
                if projects.insert(service.compose_project.as_deref().unwrap_or_default()) {
                    plan.compose(service, inventory)?;
                }
            }
            Some(id) => {
                if running.get(id) == Some(&service.identity) {
                    plan.containers.insert(id.clone());
                }
            }
        }
    }
    let gone = l(
        "These services are no longer running.",
        "Ces services ne tournent plus.",
    );
    Ok(plan.execute(force)?.report(Wording {
        gone,
        gone_ports: gone,
        ports: l(
            "Group stopped, but some ports are still in use.",
            "Groupe arrêté, mais certains ports sont encore utilisés.",
        ),
        done: l(
            "Group stopped. Its ports are free.",
            "Groupe arrêté. Ses ports sont libérés.",
        ),
        ..Wording::default()
    }))
}

/// Asks an application to quit like ⌘Q, or forces it like "Force Quit".
/// False when the process is not a registered application.
fn quit_app(pid: u32, force: bool) -> bool {
    use objc2_app_kit::NSRunningApplication;
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid as libc::pid_t).is_some_and(
        |app| {
            if force {
                app.forceTerminate()
            } else {
                app.terminate()
            }
        },
    )
}

/// Quits the applications and stops the processes chosen in the Processes
/// view. Each target was resolved from the last sample; processes that
/// have exited since are skipped, the others are revalidated.
pub fn stop_activity(targets: Vec<(String, Target)>, force: bool) -> Result<Stopped, String> {
    let table = process::table()?;
    let uid = unsafe { libc::geteuid() };
    let live = |p: &ProcessSummary| alive(&table, p.pid, &p.identity);
    let mut watched: Vec<(String, bool, Vec<ProcessSummary>)> = Vec::new();
    let mut signals: Vec<ProcessSummary> = Vec::new();
    let mut apps: Vec<ProcessSummary> = Vec::new();
    for (id, target) in targets {
        match target {
            Target::App {
                main: Some(main), ..
            } => {
                if !live(&main) {
                    continue;
                }
                if table.get(&main.pid).is_none_or(|p| p.uid != uid) {
                    return Err(l(
                        "The process identity has changed. Refresh the list.",
                        "L’identité du processus a changé. Actualisez la liste.",
                    )
                    .into());
                }
                watched.push((id, true, vec![main.clone()]));
                apps.push(main);
            }
            Target::App { members, .. } => {
                let members: Vec<ProcessSummary> =
                    members.into_iter().filter(|m| live(m)).collect();
                if !members.is_empty() {
                    signals.extend(members.iter().cloned());
                    watched.push((id, false, members));
                }
            }
            Target::Process(process) => {
                if live(&process) {
                    signals.push(process.clone());
                    watched.push((id, false, vec![process]));
                }
            }
        }
    }
    if watched.is_empty() {
        return Ok(Stopped {
            result: StopResult {
                stopped: true,
                message: l(
                    "These processes are no longer running.",
                    "Ces processus ne tournent plus.",
                )
                .into(),
                remaining_ports: vec![],
            },
            resisting: vec![],
        });
    }
    for main in &apps {
        // Not a registered application: a signal does the same job.
        if !quit_app(main.pid, force) {
            signals.push(main.clone());
        }
    }
    signals.sort_by_key(|p| p.pid);
    signals.dedup_by_key(|p| p.pid);
    send_signals(&signals, force)?;
    // An application may take a moment to save and close its windows.
    let everything: Vec<ProcessSummary> = watched.iter().flat_map(|(_, _, m)| m.clone()).collect();
    let limit = if apps.is_empty() || force { 2 } else { 5 };
    let survivors = wait_exit(&everything, Duration::from_secs(limit))?;
    let resisting: Vec<(String, bool)> = watched
        .into_iter()
        .filter(|(_, _, members)| members.iter().any(|m| survivors.contains(&m.pid)))
        .map(|(id, app, _)| (id, app))
        .collect();
    let message = if resisting.is_empty() {
        l(
            "Done. The selection no longer runs.",
            "C’est fait. La sélection ne tourne plus.",
        )
    } else if resisting.iter().any(|(_, app)| *app) && !force {
        l(
            "Some applications have not quit. They may be waiting for you, for example to save a document. You can force them to quit.",
            "Certaines applications ne se sont pas fermées. Elles attendent peut-être votre réponse, par exemple pour enregistrer un document. Vous pouvez forcer leur fermeture.",
        )
    } else {
        l(
            "Some processes resist the normal stop. You can force them to stop.",
            "Certains processus résistent à l’arrêt normal. Vous pouvez forcer leur arrêt.",
        )
    };
    Ok(Stopped {
        result: StopResult {
            stopped: resisting.is_empty(),
            message: message.into(),
            remaining_ports: vec![],
        },
        resisting: resisting.into_iter().map(|(id, _)| id).collect(),
    })
}

/// Editors proposed by "Ouvrir dans l’éditeur": (name, bundle).
pub const EDITORS: &[(&str, &str)] = &[
    ("Visual Studio Code", "Visual Studio Code.app"),
    ("Cursor", "Cursor.app"),
    ("Zed", "Zed.app"),
    ("Windsurf", "Windsurf.app"),
    ("WebStorm", "WebStorm.app"),
    ("IntelliJ IDEA", "IntelliJ IDEA.app"),
    ("IntelliJ IDEA CE", "IntelliJ IDEA CE.app"),
    ("PyCharm", "PyCharm.app"),
    ("RustRover", "RustRover.app"),
    ("Sublime Text", "Sublime Text.app"),
    ("Nova", "Nova.app"),
    ("Xcode", "Xcode.app"),
];

fn editor_path(bundle: &str) -> Option<String> {
    let home = std::env::var("HOME").unwrap_or_default();
    [
        format!("/Applications/{bundle}"),
        format!("{home}/Applications/{bundle}"),
    ]
    .into_iter()
    .find(|p| Path::new(p).is_dir())
}

pub fn editors() -> Vec<String> {
    EDITORS
        .iter()
        .filter(|(_, bundle)| editor_path(bundle).is_some())
        .map(|(name, _)| name.to_string())
        .collect()
}

/// Opens the repository (or working folder) of an inventoried service in
/// Finder or in a known editor. `open` receives structured arguments.
pub fn open_folder(service: &Service, editor: Option<&str>) -> Result<String, String> {
    if service.cwd.is_empty() || service.cwd == "/" {
        return Err(l(
            "Project folder unavailable",
            "Dossier du projet non disponible",
        )
        .into());
    }
    let folder = project::root(&service.cwd)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| service.cwd.clone());
    if !Path::new(&folder).is_dir() {
        return Err(l("This folder no longer exists", "Ce dossier n’existe plus").into());
    }
    let app = match editor {
        Some(name) => {
            let (_, bundle) = EDITORS
                .iter()
                .find(|(n, _)| *n == name)
                .ok_or(l("Unknown editor", "Éditeur inconnu"))?;
            Some(editor_path(bundle).ok_or(l(
                "This editor is not installed",
                "Cet éditeur n’est pas installé",
            ))?)
        }
        None => None,
    };
    let mut args = Vec::new();
    if let Some(app) = &app {
        args.extend(["-a", app.as_str()]);
    }
    args.push(folder.as_str());
    process::output("/usr/bin/open", &args, Duration::from_secs(5))?;
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        process::{Command, Stdio},
    };

    struct Fixture(std::process::Child);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn stop_only_owned_fixture_and_verify_ports() {
        let child=Command::new("node").args(["-e","process.on('SIGTERM',()=>{});const s=require('net').createServer();s.listen(0,'127.0.0.1',()=>console.log(s.address().port));"])
            .stdout(Stdio::piped()).spawn().expect("Node.js doit être installé pour ce test macOS");
        let mut fixture = Fixture(child);
        let mut line = String::new();
        BufReader::new(fixture.0.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let port = line.trim().parse::<u16>().unwrap();
        let service = scan::snapshot()
            .unwrap()
            .services
            .into_iter()
            .find(|s| s.pid == fixture.0.id())
            .expect("Le serveur temporaire doit être détecté");
        assert!(service.ports.contains(&port));
        assert!(service.stoppable);
        // Same PID, other start time: a reused PID must never receive a signal.
        let mut stale = service.clone();
        stale.identity = "Mon Jan  1 00:00:00 2001".into();
        let result = stop(stale, &[], false, Scope::Service).unwrap();
        assert!(result.stopped);
        assert!(
            fixture.0.try_wait().unwrap().is_none(),
            "Une identité périmée ne doit envoyer aucun signal"
        );
        let result = stop(service.clone(), &[], false, Scope::Service).unwrap();
        assert!(!result.stopped);
        assert!(result.remaining_ports.contains(&port));
        let result = stop(service, &[], true, Scope::Service).unwrap();
        assert!(result.stopped);
        assert!(result.remaining_ports.is_empty());
        let _ = fixture.0.wait();
    }

    /// Kills the whole fixture process group, even when the test fails.
    struct Group(std::process::Child);
    impl Drop for Group {
        fn drop(&mut self) {
            unsafe { libc::killpg(self.0.id() as i32, libc::SIGKILL) };
            let _ = self.0.wait();
        }
    }

    #[test]
    fn stop_launcher_group_created_by_the_test() {
        use std::os::unix::process::CommandExt;
        let dir = std::env::temp_dir().join(format!("portlight-group-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Named like a supervisor so that Portlight recognizes the launcher.
        let launcher = dir.join("nodemon.js");
        std::fs::write(
            &launcher,
            "require('child_process').spawn(process.execPath,['-e',\"const s=require('net').createServer();s.listen(0,'127.0.0.1',()=>console.log(s.address().port))\"],{stdio:'inherit'});",
        )
        .unwrap();
        // `; true` keeps the shell as the launcher's parent, like a terminal.
        let script = format!("node '{}'; true", launcher.display());
        let child = Command::new("/bin/sh")
            .args(["-c", &script])
            .process_group(0)
            .stdout(Stdio::piped())
            .spawn()
            .expect("Node.js doit être installé pour ce test macOS");
        let mut fixture = Group(child);
        let mut line = String::new();
        BufReader::new(fixture.0.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let port = line.trim().parse::<u16>().unwrap();
        let service = scan::snapshot()
            .unwrap()
            .services
            .into_iter()
            .find(|s| s.kind == "process" && s.ports.contains(&port))
            .expect("Le serveur temporaire doit être détecté");
        let group = &service.launch_group;
        assert_eq!(group.len(), 2, "Lanceur et serveur : {group:?}");
        assert!(group[0].command.contains("nodemon.js"));
        assert_eq!(group[1].pid, service.pid);
        assert_eq!(group[1].ports, vec![port]);
        assert_eq!(
            service.parents[1].pid,
            fixture.0.id(),
            "Le shell du test est le grand-parent"
        );
        let result = stop(service, &[], false, Scope::Group).unwrap();
        assert!(result.stopped, "{}", result.message);
        assert!(result.remaining_ports.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stop_activity_targets_created_by_the_test() {
        let target = |child: &std::process::Child| {
            let table = process::table().unwrap();
            let entry = &table[&child.id()];
            Target::Process(ProcessSummary {
                pid: entry.pid,
                name: "fixture".into(),
                command: entry.command.clone(),
                ports: vec![],
                identity: entry.identity.clone(),
            })
        };
        let quiet = Fixture(Command::new("/bin/sleep").arg("30").spawn().unwrap());
        // Ignores SIGTERM: only the force stop ends it.
        let stubborn = Command::new("node")
            .args([
                "-e",
                "process.on('SIGTERM',()=>{});console.log('ready');setInterval(()=>{},1000)",
            ])
            .stdout(Stdio::piped())
            .spawn()
            .expect("Node.js doit être installé pour ce test macOS");
        let mut stubborn = Fixture(stubborn);
        let mut line = String::new();
        BufReader::new(stubborn.0.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let normal = stop_activity(
            vec![
                ("pid:quiet".into(), target(&quiet.0)),
                ("pid:stubborn".into(), target(&stubborn.0)),
            ],
            false,
        )
        .unwrap();
        assert!(!normal.result.stopped);
        assert_eq!(normal.resisting, vec!["pid:stubborn".to_string()]);
        let forced =
            stop_activity(vec![("pid:stubborn".into(), target(&stubborn.0))], true).unwrap();
        assert!(forced.result.stopped, "{}", forced.result.message);
        // Gone meanwhile: nothing is signaled, nothing fails.
        let gone = Target::Process(ProcessSummary {
            pid: quiet.0.id(),
            name: "fixture".into(),
            command: String::new(),
            ports: vec![],
            identity: "Mon Jan  1 00:00:00 2001".into(),
        });
        let result = stop_activity(vec![("pid:gone".into(), gone)], false).unwrap();
        assert!(result.result.stopped && result.resisting.is_empty());
    }

    #[test]
    fn stop_many_processes_created_by_the_test() {
        use std::os::unix::process::CommandExt;
        let dir = std::env::temp_dir().join(format!("portlight-many-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let launcher = dir.join("nodemon.js");
        std::fs::write(
            &launcher,
            "require('child_process').spawn(process.execPath,['-e',\"const s=require('net').createServer();s.listen(0,'127.0.0.1',()=>console.log(s.address().port))\"],{stdio:'inherit'});",
        )
        .unwrap();
        let script = format!("node '{}'; true", launcher.display());
        let grouped = Command::new("/bin/sh")
            .args(["-c", &script])
            .process_group(0)
            .stdout(Stdio::piped())
            .spawn()
            .expect("Node.js doit être installé pour ce test macOS");
        let mut grouped = Group(grouped);
        // Ignores SIGTERM: only the force stop ends it.
        let stubborn = Command::new("node").args(["-e","process.on('SIGTERM',()=>{});const s=require('net').createServer();s.listen(0,'127.0.0.1',()=>console.log(s.address().port));"])
            .stdout(Stdio::piped()).spawn().expect("Node.js doit être installé pour ce test macOS");
        let mut stubborn = Fixture(stubborn);
        let port = |out: std::process::ChildStdout| {
            let mut line = String::new();
            BufReader::new(out).read_line(&mut line).unwrap();
            line.trim().parse::<u16>().unwrap()
        };
        let grouped_port = port(grouped.0.stdout.take().unwrap());
        let stubborn_port = port(stubborn.0.stdout.take().unwrap());
        let inventory = scan::snapshot().unwrap().services;
        let find = |port: u16| {
            inventory
                .iter()
                .find(|s| s.kind == "process" && s.ports.contains(&port))
                .cloned()
                .expect("Les serveurs temporaires doivent être détectés")
        };
        let (a, b) = (find(grouped_port), find(stubborn_port));
        assert_eq!(a.launch_group.len(), 2, "Lanceur et serveur");
        let normal = stop_many(&[a, b.clone()], &inventory, false).unwrap();
        assert!(!normal.result.stopped);
        assert_eq!(normal.resisting, vec![b.id.clone()]);
        assert_eq!(normal.result.remaining_ports, vec![stubborn_port]);
        let forced = stop_many(&[b], &inventory, true).unwrap();
        assert!(forced.result.stopped, "{}", forced.result.message);
        assert!(forced.resisting.is_empty());
        assert!(scan::listening_ports()
            .unwrap()
            .is_disjoint(&[grouped_port, stubborn_port].into()));
        let _ = stubborn.0.wait();
        let _ = std::fs::remove_dir_all(dir);
    }
}
