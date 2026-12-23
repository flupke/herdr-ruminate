use std::env;

use review_repository::repository::Repository;
use review_store::ReviewStore;

#[derive(clap::Args)]
pub(super) struct ReviewCommits {
    #[arg(help = "Commits to review, as a jj revset")]
    revset: String,
}

impl ReviewCommits {
    pub(super) fn run(&self) -> eyre::Result<()> {
        let repository = Repository::discover(env::current_dir()?)?;
        let range = repository.resolve_range(&self.revset)?;
        let store = ReviewStore::open(
            reviewer_dirs::create_state_root()?,
            repository.shared_store()?,
        )?;
        if let Some(refusal) = repository.edit_range(&range)?.refusal() {
            eyre::bail!(refusal);
        }
        let group = (range.first != range.last).then_some(range);
        store.save_commit_range(repository.root(), group.as_ref())?;
        repository.set_range(group);
        println!("Reviewing {}", repository.current_identity()?.title());
        Ok(())
    }
}
