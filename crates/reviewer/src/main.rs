use reviewer::runtime::{Ending, Runtime};

fn main() -> eyre::Result<()> {
    match Runtime::from_env()?.run()? {
        Ending::Stopped => Ok(()),
        Ending::Restart => Err(eyre::eyre!(
            "Could not restart the reviewer: {}",
            reviewer_restart::exec_again()
        )),
    }
}
