use std::{
    fs::{self, write},
    io::{self, Read, Write},
    net::TcpStream,
    path::Path,
};

use clap::Parser;
use imap::{Client, Session, types::Fetch};
use rustls_connector::RustlsConnector;

const DEFAULT_IMAPS_PORT: u16 = 993;

#[derive(Debug, Parser)]
struct Args {
    #[arg(short, long)]
    username: String,
    #[arg(short, long)]
    password: String,
    #[arg(short, long)]
    server: String,
    #[arg(short, long)]
    debug: bool,
    #[arg(long)]
    destination: String,
    #[arg(short, long)]
    limit: Option<u64>,
    #[arg(short, long)]
    mailbox: String,
    #[arg(short, long)]
    remove: bool,
}

macro_rules! debug {
    ($args:expr, $($arg:tt)*) => {
        if $args.debug {
            println!($($arg)*);
        }
    };
}

fn main() -> Result<(), String> {
    let args = Args::parse();
    run(&args)
}

fn run(args: &Args) -> Result<(), String> {
    debug!(args, "opening session on {} for {}", args.server, args.username);

    let client = connect(args)?;
    debug!(args, "connected to {}", args.server);

    let mut session = client
        .login(&args.username, &args.password)
        .map_err(|(error, _client)| format!("failed to open session: {error:?}"))?;
    debug!(args, "session opened");

    session
        .select(&args.mailbox)
        .map_err(|error| format!("failed to select {}: {error}", args.mailbox))?;

    fs::create_dir_all(&args.destination)
        .map_err(|error| format!("failed to create destination dir: {error}"))?;

    download_messages(&mut session, args);

    if args.remove {
        session
            .expunge()
            .map_err(|error| format!("failed to expunge mailbox: {error}"))?;
    }

    Ok(())
}

fn connect(args: &Args) -> Result<Client<impl Read + Write>, String> {
    let stream = TcpStream::connect((args.server.as_str(), DEFAULT_IMAPS_PORT))
        .map_err(|err| err.to_string())?;
    let tls = RustlsConnector::new_with_native_certs().map_err(|err| err.to_string())?;
    let tls_stream = tls
        .connect(&args.server, stream)
        .map_err(|err| err.to_string())?;
    Ok(Client::new(tls_stream))
}

fn download_messages<T: Read + Write>(session: &mut Session<T>, args: &Args) {
    let mut position: u64 = 1;

    loop {
        let fetches = match session.fetch(position.to_string(), "RFC822") {
            Ok(fetches) => fetches,
            Err(error) => {
                eprintln!("failed to fetch message at position {position}: {error}");
                break;
            }
        };

        let Some(message) = fetches.first() else {
            debug!(args, "no more messages");
            break;
        };

        debug!(args, "found message at position: {position}");
        process_message(session, args, position, message);

        if args.limit == Some(position) {
            break;
        }
        position += 1;
    }
}

fn process_message<T: Read + Write>(
    session: &mut Session<T>,
    args: &Args,
    position: u64,
    message: &Fetch,
) {
    let Some(body) = message.body() else {
        eprintln!("no body found for message at position: {position}");
        return;
    };

    match std::str::from_utf8(body) {
        Ok(body) => match save_message(&args.destination, position, body) {
            Ok(()) => {
                if args.remove {
                    mark_as_deleted(session, position);
                }
            }
            Err(error) => eprintln!("{error}"),
        },
        Err(error) => {
            eprintln!(
                "couldn't parse body for message at position {position} (deleting anyway): {error}"
            );
            mark_as_deleted(session, position);
        }
    }
}

fn save_message(destination: &str, position: u64, body: &str) -> io::Result<()> {
    let path = Path::new(destination).join(format!("{position}.eml"));
    write(path, body)
}

fn mark_as_deleted<T: Read + Write>(session: &mut Session<T>, position: u64) {
    if let Err(error) = session.store(position.to_string(), "+FLAGS (\\Deleted)") {
        eprintln!("failed to mark message at position {position} as deleted: {error}");
    }
}
