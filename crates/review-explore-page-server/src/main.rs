mod changed_source;
mod control;
mod conversation;
mod overview;
mod question_parts;
mod rich;
mod round_data;
mod sessions;
mod settings;
mod short;
mod tally;

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use review_explore_page::{ExplorePage, Hosts, PageEvent, PageFiles, Token, page_listener};

use crate::round_data::Data;
use crate::sessions::{Clock, Sessions};

#[derive(Parser)]
#[command(
    about = "Serve a sample Explore round on localhost",
    args_override_self = true
)]
struct Options {
    #[arg(
        long,
        default_value_t = 8790,
        help = "Listen on this port (0 selects a free port)"
    )]
    port: u16,
    #[arg(
        long,
        help = "Use this page token instead of a random token",
        allow_hyphen_values = true
    )]
    token: Option<String>,
    #[arg(long, value_enum, default_value_t = Data::Short, help = "Choose the sample round")]
    data: Data,
    #[cfg_attr(
        debug_assertions,
        arg(
            long,
            allow_hyphen_values = true,
            value_name = "DIR",
            help = "Watch page files in this directory"
        )
    )]
    #[cfg_attr(not(debug_assertions), arg(skip))]
    dev: Option<PathBuf>,
    #[arg(long, help = "Keep the clock fixed for reproducible screenshots")]
    fixed_clock: bool,
}

fn main() -> ExitCode {
    match serve(Options::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("explore-page-server: {error}");
            ExitCode::FAILURE
        }
    }
}

fn serve(options: Options) -> Result<(), String> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, options.port));
    let listener = std::net::TcpListener::bind(address)
        .and_then(|listener| listener.set_nonblocking(true).map(|()| listener))
        .map_err(|error| format!("cannot listen on {address}: {error}"))?;
    let port = listener
        .local_addr()
        .map_err(|error| error.to_string())?
        .port();
    let templates = match options.dev {
        Some(root) => PageFiles::from_dir(root.clone())
            .map_err(|error| format!("cannot watch {}: {error}", root.display()))?,
        None => PageFiles::embedded(),
    };

    let sessions = Sessions::new(
        options.data.rounds(),
        if options.fixed_clock {
            Clock::Fixed
        } else {
            Clock::Real
        },
    );
    let token = match options.token {
        Some(token) => Token::chosen(token)?,
        None => Token::random(),
    };
    let url = token.loopback_url(port);
    sessions.open(token, 1, None);
    let page = ExplorePage::new(sessions.clone(), Hosts::loopback(port), templates, log);
    let app = page.into_router(control::router(sessions.clone())).layer(
        axum::middleware::from_fn_with_state(sessions, control::away),
    );

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    runtime.block_on(async move {
        let listener =
            tokio::net::TcpListener::from_std(listener).map_err(|error| error.to_string())?;
        println!("Explore page: {url}");
        axum::serve(page_listener(listener), app)
            .await
            .map_err(|error| error.to_string())
    })
}

fn log(event: PageEvent) {
    match event {
        PageEvent::UnknownHost => println!("refused: unknown host"),
        PageEvent::ForeignOrigin => println!("refused: foreign origin"),
        PageEvent::WrongToken => println!("refused: wrong token"),
        PageEvent::CspViolation(report) => println!("csp violation: {report:?}"),
    }
}
