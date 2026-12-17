//! The dispatcher on a `LocalHost`: what the Android library does, without
//! a window or a toolkit.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use corvene_store::Store;

use super::local::{LocalHost, Msg, run_until_idle};
use super::{Host, StateHandle};
use crate::dispatcher::Dispatcher;
use crate::persistence::Settings;

fn git(dir: &Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

/// Runs the loop until `done` holds or `timeout` passes.
fn run_until(
    host: &mut LocalHost,
    rx: &std::sync::mpsc::Receiver<Msg>,
    timeout: Duration,
    mut done: impl FnMut(&LocalHost) -> bool,
) -> bool {
    let started = Instant::now();
    while started.elapsed() < timeout {
        run_until_idle(host, rx, Duration::from_millis(50));
        if done(host) {
            return true;
        }
    }
    done(host)
}

#[test]
fn init_adds_a_repository_and_loads_its_status() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    std::fs::write(repo.join("README.md"), "hello\n").unwrap();
    git(&repo, &["add", "README.md"]);
    git(&repo, &["commit", "-q", "-m", "one"]);
    std::fs::write(repo.join("README.md"), "hello world\n").unwrap();

    let store = Arc::new(Store::open_in(dir.path().join("store")).unwrap());
    let (mut host, rx) = LocalHost::bare();
    let versions_before = host.version();
    Dispatcher::init(
        store,
        Settings::default(),
        Default::default(),
        Default::default(),
        &mut host,
    );
    assert!(host.has_state());
    assert!(StateHandle.read(&host).repositories.is_empty());

    Dispatcher::add_repository(repo.clone(), &mut host);
    let loaded = run_until(&mut host, &rx, Duration::from_secs(20), |host| {
        let s = host.state_ref();
        s.selected
            .and_then(|id| s.repo_states.get(&id))
            .and_then(|rs| rs.status.as_ref())
            .is_some()
    });
    assert!(loaded, "the repository's status never loaded");

    let s = host.state_ref();
    assert_eq!(s.repositories.len(), 1);
    let id = s.selected.unwrap();
    let status = s.repo_states[&id].status.as_ref().unwrap();
    assert_eq!(status.files.len(), 1, "{:?}", status.files);
    assert_eq!(status.files[0].path, "README.md");
    assert!(host.version() > versions_before, "updates notified");
}

#[test]
fn commit_and_push_waits_for_the_tag_on_the_new_commit() {
    use crate::commit_checks::CommitChecks;
    use corvene_test_support::exec_ok;

    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let remote = dir.path().join("remote.git");
    git(dir.path(), &["init", "-q", "-b", "main", "repo"]);
    git(dir.path(), &["init", "-q", "--bare", "remote.git"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    git(&repo, &["config", "tag.gpgsign", "false"]);
    git(&repo, &["commit", "--allow-empty", "-qm", "initial"]);
    git(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(&repo, &["push", "-qu", "origin", "main"]);
    std::fs::write(repo.join("README.md"), "release\n").unwrap();

    let store = Arc::new(Store::open_in(dir.path().join("store")).unwrap());
    let (mut host, rx) = LocalHost::bare();
    let (flags, _) = crate::flags::env::parse("736-commit-and-push=on");
    Dispatcher::init(
        store,
        Settings::default(),
        Default::default(),
        flags,
        &mut host,
    );
    Dispatcher::add_repository(repo.clone(), &mut host);
    assert!(run_until(&mut host, &rx, Duration::from_secs(20), |host| {
        host.state_ref().selected_state().is_some_and(|rs| {
            rs.status
                .as_ref()
                .is_some_and(|status| !status.files.is_empty())
        })
    }));
    let id = host.state_ref().selected.unwrap();
    Dispatcher::update_commit_options(id, |opts| opts.push_after_commit = true, &mut host);
    Dispatcher::commit_with(
        id,
        "release".into(),
        String::new(),
        CommitChecks {
            tag: Some("v1".into()),
            ..Default::default()
        },
        &mut host,
    );
    assert!(run_until(&mut host, &rx, Duration::from_secs(20), |host| {
        host.state_ref()
            .repo_states
            .get(&id)
            .is_some_and(|rs| rs.commit_nonce == 1 && !rs.push_pull_in_progress)
    }));
    let head = exec_ok(["rev-parse", "HEAD"], &repo).stdout;
    assert_eq!(
        exec_ok(["rev-parse", "refs/heads/main"], &remote).stdout,
        head
    );
    assert_eq!(
        exec_ok(["rev-parse", "refs/tags/v1^{commit}"], &remote).stdout,
        head
    );
    assert!(
        host.state_ref()
            .repository(id)
            .unwrap()
            .tags_to_push
            .is_empty()
    );

    Dispatcher::update_commit_options(id, |opts| opts.allow_empty_commit = true, &mut host);
    Dispatcher::commit_with(
        id,
        "duplicate tag".into(),
        String::new(),
        CommitChecks {
            tag: Some("v1".into()),
            ..Default::default()
        },
        &mut host,
    );
    assert!(run_until(&mut host, &rx, Duration::from_secs(20), |host| {
        host.state_ref().repo_states[&id].commit_nonce == 2
    }));
    assert!(matches!(
        host.state_ref().popup(),
        Some(crate::state::Popup::Error { title, .. })
            if title == crate::i18n::tr("Could not create tag")
    ));
    assert_ne!(exec_ok(["rev-parse", "HEAD"], &repo).stdout, head);
    assert_eq!(
        exec_ok(["rev-parse", "refs/heads/main"], &remote).stdout,
        head
    );
}

#[test]
fn only_the_tab_strip_picker_keeps_the_current_tab() {
    use crate::persistence::StoreExt;
    use crate::state::Foldout;
    use corvene_models::Repository;

    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open_in(dir.path().join("store")).unwrap());
    let repos = [1, 2, 3].map(|id| Repository::new(id, dir.path().join(id.to_string())));
    store.save_repositories(&repos).unwrap();
    let (mut host, _rx) = LocalHost::bare();
    let (flags, _) = crate::flags::env::parse("430-repository-tabs=on");
    Dispatcher::init(
        store,
        Settings::default(),
        Default::default(),
        flags,
        &mut host,
    );

    Dispatcher::toggle_foldout(Foldout::RepositoryNewTab, &mut host);
    Dispatcher::select_repository_row(&repos[1], &mut host);
    assert_eq!(host.state_ref().tabs, [1, 2]);
    assert_eq!(host.state_ref().selected, Some(2));
    assert_eq!(host.state_ref().foldout, None);

    Dispatcher::toggle_foldout(Foldout::RepositoryNewTab, &mut host);
    Dispatcher::select_repository_row(&repos[0], &mut host);
    assert_eq!(host.state_ref().tabs, [1, 2]);
    assert_eq!(host.state_ref().selected, Some(1));

    Dispatcher::toggle_foldout(Foldout::RepositoryNewTab, &mut host);
    Dispatcher::close_foldout(&mut host);
    Dispatcher::toggle_foldout(Foldout::Repository, &mut host);
    Dispatcher::select_repository_row(&repos[2], &mut host);
    assert_eq!(host.state_ref().tabs, [3, 2]);
    assert_eq!(host.state_ref().selected, Some(3));
}

fn clone_fixture(dir: &Path) -> (LocalHost, std::sync::mpsc::Receiver<Msg>, String, u64) {
    use crate::persistence::StoreExt;
    use corvene_models::Repository;

    git(dir, &["init", "-q", "-b", "main", "source"]);
    let source = dir.join("source");
    git(
        &source,
        &["commit", "--allow-empty", "--no-gpg-sign", "-qm", "one"],
    );
    let url = source.to_string_lossy().into_owned();
    let store = Arc::new(Store::open_in(dir.join("store")).unwrap());
    let original = store.next_repository_id().unwrap();
    store
        .save_repositories(&[Repository::new(original, source)])
        .unwrap();
    let (mut host, rx) = LocalHost::bare();
    let (flags, _) = crate::flags::env::parse("430-repository-tabs=on,232-clone-local-sources=on");
    Dispatcher::init(
        store,
        Settings::default(),
        Default::default(),
        flags,
        &mut host,
    );
    (host, rx, url, original)
}

#[test]
fn clone_tabs_keep_the_original_repository_and_respect_tab_switches() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, rx, url, original) = clone_fixture(dir.path());
    let wait_for_clone = |host: &mut LocalHost, count: usize| {
        assert!(run_until(host, &rx, Duration::from_secs(20), |host| {
            let s = host.state_ref();
            s.cloning.repositories().is_empty() && s.repositories.len() == count
        }));
    };

    Dispatcher::clone_repository(url.clone(), dir.path().join("background"), None, &mut host);
    let s = host.state_ref();
    let pending = s.selected_clone().unwrap().id;
    assert_eq!(s.selected, None);
    assert_eq!(s.tabs, [original, pending]);
    let saved = s.saved_workspaces();
    assert_eq!(saved[0].tabs, [original]);
    assert_eq!(saved[0].selected, Some(original));

    // The foreground loop has not yet applied the result, even for a fast local clone.
    Dispatcher::step_tab(false, &mut host);
    assert!(host.state_ref().selected_clone().is_none());
    assert_eq!(host.state_ref().selected, Some(original));
    wait_for_clone(&mut host, 2);
    let s = host.state_ref();
    let background = s.repositories[1].id;
    assert_eq!(s.tabs, [original, background]);
    assert_eq!(s.selected, Some(original));

    Dispatcher::clone_repository(url, dir.path().join("foreground"), None, &mut host);
    wait_for_clone(&mut host, 3);
    let s = host.state_ref();
    let foreground = s.repositories[2].id;
    assert_eq!(s.tabs, [original, foreground, background]);
    assert_eq!(s.selected, Some(foreground));

    let missing = dir.path().join("missing").to_string_lossy().into_owned();
    Dispatcher::clone_repository(missing, dir.path().join("failed"), None, &mut host);
    assert!(host.state_ref().selected_clone().is_some());
    wait_for_clone(&mut host, 3);
    let s = host.state_ref();
    assert_eq!(s.tabs, [original, foreground, background]);
    assert_eq!(s.selected, Some(foreground));
    assert!(s.selected_clone().is_none());
}

#[test]
fn switching_away_from_a_clone_keeps_the_rest_of_its_queue_in_the_background() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, rx, url, original) = clone_fixture(dir.path());
    let items = ["one", "two"].map(|name| (url.clone(), dir.path().join(name)));
    Dispatcher::clone_repositories(items.into(), false, Default::default(), &mut host);

    // Deliver just the lookup result, before even a fast local clone can finish.
    let (send, one) = std::sync::mpsc::channel();
    let deadline = Instant::now() + Duration::from_secs(20);
    while host.state_ref().selected_clone().is_none() {
        let message = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        send.send(message).unwrap();
        run_until_idle(&mut host, &one, Duration::ZERO);
    }
    Dispatcher::step_tab(false, &mut host);
    assert!(run_until(&mut host, &rx, Duration::from_secs(20), |host| {
        let s = host.state_ref();
        s.repositories.len() == 3 && s.cloning.repositories().is_empty()
    }));
    assert_eq!(host.state_ref().selected, Some(original));
    assert_eq!(host.state_ref().tabs.len(), 3);
}

#[test]
fn a_banner_timer_clears_on_the_loop() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open_in(dir.path().join("store")).unwrap());
    let (mut host, rx) = LocalHost::bare();
    Dispatcher::init(
        store,
        Settings::default(),
        Default::default(),
        Default::default(),
        &mut host,
    );
    run_until_idle(&mut host, &rx, Duration::from_millis(100));
    let version = host.version();
    // a state update from a main-thread future is applied and notified
    let cx: &dyn Host = &host;
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(10))
            .await;
        StateHandle.update(cx, |s, cx| {
            s.banner_nonce += 1;
            cx.notify();
        });
    });
    assert!(run_until(&mut host, &rx, Duration::from_secs(5), |host| {
        host.version() > version
    }));
}
