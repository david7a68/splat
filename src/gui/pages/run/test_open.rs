//! How the run page's tests open a run: one copy of each step, each with its check that the
//! run opened, for the run page's tests and captures and the other pages' tests.
use crate::Page;
use crate::gui::harness::Shell;

/// Close the open run, if any, as Close fight does when nothing waits.
fn close(shell: &mut Shell) {
    shell.update(|root, _, cx| {
        if root.app.encounters.has_run() {
            let campaign = root.app.campaigns.active_campaign().expect("the campaign");
            root.app.encounters.close_shown_run(&campaign);
            root.app.run_page_end(true);
        }
        cx.notify();
    });
    assert!(
        !shell.read(|root| root.app.encounters.has_run()),
        "the run closes"
    );
}

/// The fixture’s run in progress, opened as Resume opens it.
pub(crate) fn open_saved(shell: &mut Shell, name: &str) {
    close(shell);
    shell.update(|root, _, cx| {
        let campaign = root
            .app
            .campaigns
            .active_campaign()
            .expect("the fixture’s campaign");
        let modules = root.app.campaigns.modules().to_vec();
        root.app.encounters.refresh_now(&campaign, &modules);
        let runs = root.app.encounters.saved_runs();
        let path = runs
            .iter()
            .find(|run| run.encounter == name || run.label.contains(name))
            .unwrap_or_else(|| {
                panic!(
                    "no saved run of {name}: {:?}",
                    runs.iter().map(|run| &run.encounter).collect::<Vec<_>>()
                )
            })
            .path
            .clone();
        root.app.encounters.open_saved_run(&path, &campaign);
        root.show_page(Page::Run, cx);
    });
    assert!(
        shell.read(|root| root.app.encounters.has_run()),
        "the run opens"
    );
}

/// A new run of an encounter, in setup, as `Start fight` starts it.
pub(crate) fn start(shell: &mut Shell, path: &str) {
    close(shell);
    shell.update(|root, _, cx| {
        let campaign = root
            .app
            .campaigns
            .active_campaign()
            .expect("the fixture’s campaign");
        let modules = root.app.campaigns.modules().to_vec();
        root.app.encounters.refresh_now(&campaign, &modules);
        root.app.encounters.run_path(path, &campaign, &modules);
        root.show_page(Page::Run, cx);
    });
    assert!(
        shell.read(|root| root.app.encounters.has_run()),
        "the run starts"
    );
}
