//! How the run page's tests open a run: one copy of each step, each with its check that the
//! run opened, for the run page's tests and captures and the other pages' tests.
use crate::Page;
use crate::gui::harness::Shell;

/// Close the open run, if any, as Close fight does when nothing waits.
fn close(shell: &mut Shell) {
    shell.update(|root, _, cx| {
        if root.app.encounters.has_run() {
            let campaign = root.app.campaigns.active_campaign().expect("the campaign");
            root.app.close_shown_run(&campaign);
            root.app.run_page_end(true);
        }
        cx.notify();
    });
    assert!(
        !shell.read(|root| root.app.encounters.has_run()),
        "the run closes"
    );
}

/// Read the encounters and the saved runs of the campaign again.
pub(crate) fn read_fights(app: &mut crate::Splat) -> crate::persistence::Campaign {
    let campaign = app.campaigns.active_campaign();
    let campaign = campaign.expect("the fixture’s campaign");
    app.encounters
        .refresh_now(&campaign, app.campaigns.modules());
    campaign
}

/// The fixture’s run in progress, opened as Resume opens it. The page stays.
pub(crate) fn resume_saved(app: &mut crate::Splat, name: &str) {
    let campaign = read_fights(app);
    let runs = app.encounters.saved_runs();
    let mut named = runs
        .iter()
        .filter(|run| run.encounter == name || run.label.contains(name));
    let path = named.next().map(|run| run.path.clone());
    let path = path.unwrap_or_else(|| {
        let names: Vec<_> = runs.iter().map(|run| &run.encounter).collect();
        panic!("no saved run of {name}: {names:?}")
    });
    app.encounters.open_saved_run(&path, &campaign);
}

fn open(shell: &mut Shell, act: impl FnOnce(&mut crate::Splat)) {
    close(shell);
    shell.update(|root, _, cx| {
        act(&mut root.app);
        root.show_page(Page::Run, cx);
    });
    assert!(
        shell.read(|root| root.app.encounters.has_run()),
        "the run opens"
    );
}

/// The fixture’s run in progress, on the run page.
pub(crate) fn open_saved(shell: &mut Shell, name: &str) {
    open(shell, |app| resume_saved(app, name));
}

/// A new run of an encounter, in setup, as `Start fight` starts it.
pub(crate) fn start(shell: &mut Shell, path: &str) {
    open(shell, |app| {
        let campaign = read_fights(app);
        app.encounters.run_path(path, &campaign).unwrap();
    });
}
