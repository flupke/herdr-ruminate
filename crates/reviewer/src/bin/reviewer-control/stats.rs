use std::env;

use review_explore_stats::{Period, Report};
use review_repository::repository::Repository;
use review_store::{ReviewStore, SavedRounds};

#[derive(clap::Args)]
pub(super) struct Stats {
    #[arg(
        long,
        value_name = "DATE|TIME",
        help = "Start at this local date or RFC 3339 time"
    )]
    since: Option<String>,
    #[arg(
        long,
        value_name = "DATE|TIME",
        help = "Include this local date or stop before this RFC 3339 time"
    )]
    until: Option<String>,
}

impl Stats {
    pub(super) fn run(self) -> eyre::Result<()> {
        let period = (self.since.is_some() || self.until.is_some())
            .then(|| Period::parse(self.since.as_deref(), self.until.as_deref()))
            .transpose()?;
        let repository = Repository::discover(env::current_dir()?)?;
        let state = reviewer_dirs::state_root()?;
        let saved = if state.exists() {
            let store = ReviewStore::open(state, repository.shared_store()?)?;
            review_state_migration::migrate(&repository, &store)?;
            store.saved_explore_rounds()?
        } else {
            SavedRounds::default()
        };
        println!("Explore rounds of {}\n", repository.root().display());
        print!("{}", Report::new(&saved, period));
        Ok(())
    }
}
