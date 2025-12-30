use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::{collections::HashMap, env};

use clap::Parser;
use log::*;
use serde::{Deserialize, Serialize};
use simplelog::{ColorChoice, CombinedLogger, Config, TermLogger, TerminalMode, WriteLogger};
use thiserror::Error;

#[derive(Error, Debug)]
enum Error {
    #[error("Couldn't connect to {socket_path}: {error}")]
    SocketConnection {
        socket_path: PathBuf,
        error: io::Error,
    },
    #[error("Couldn't bind to {socket_path}: {error}")]
    SocketBind {
        socket_path: PathBuf,
        error: io::Error,
    },
    #[error("Game not found in configuration: {0}")]
    GameNotFound(String),
    #[error("Couldn't deserialize configuration: {0}")]
    DeserializeConfig(#[from] toml::de::Error),
    #[error("Couldn't serialize configuration: {0}")]
    SerializeConfig(#[from] toml::ser::Error),
    #[error("Couldn't read configuration: {0}")]
    ReadConfig(io::Error),
    #[error("Couldn't exec command")]
    Exec(io::Error),
    #[error("Couldn't join thread")]
    Join(String),
    #[error("Couldn't spawn command")]
    CommandSpawn(io::Error),
    #[error("Couldn't wait on command")]
    CommandWait(io::Error),
    #[error("I/O error")]
    Io(#[from] io::Error),
}

type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, Deserialize, Debug)]
struct DeezIpc {
    game: HashMap<String, Game>,
}

#[derive(Serialize, Deserialize, Debug)]
struct Game {
    app_id: u32,
    exec: Vec<String>,
    cwd: Option<PathBuf>,
    #[serde(default)]
    env: HashMap<String, String>,
}

fn socket_path(app_id: u32) -> PathBuf {
    PathBuf::from(format!("/tmp/proton-deez.{app_id}.sock"))
}

// Read the game configuration from the IPC socket.
fn read_ipc(app_id: u32) -> Result<Option<Game>> {
    let socket_path = socket_path(app_id);
    let mut conn = match UnixStream::connect(&socket_path) {
        Ok(conn) => conn,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(None);
        }
        Err(error) => {
            return Err(Error::SocketConnection { socket_path, error });
        }
    };

    let mut buf = String::new();
    conn.read_to_string(&mut buf).map_err(Error::ReadConfig)?;

    toml::from_str::<Game>(&buf)
        .map(Some)
        .map_err(Error::DeserializeConfig)
}

// Run the game with the specified app id.
fn run_game(app_id: u32) -> Result<()> {
    info!("--- Running app_id {app_id} ---");

    for (k, v) in env::vars() {
        debug!("{k} = {v}");
    }

    for arg in env::args() {
        debug!("arg = {arg}");
    }

    let mut args = env::args().skip(1);
    let cmd = args.next().unwrap();
    let mut args = args.collect::<Vec<_>>();

    let mut command = Command::new(cmd);

    // If a configuration is present, replace the original executable path
    // with the one specified in the configuration, and add arguments and
    // environment variables to the execution.
    if let Some(config) = read_ipc(app_id)? {
        debug!("Received configuration {config:?}");
        let _ = args.pop();
        args.extend(config.exec);

        if let Some(cwd) = config.cwd {
            command.current_dir(cwd);
        }

        command.args(args);
        command.envs(config.env);

        info!(
            "Running command {:?} {:?}",
            command.get_program(),
            command.get_args().collect::<Vec<_>>()
        );
    } else {
        command.args(args);
        info!("No detour was setup. Running game normally");
    }

    Err(Error::Exec(command.exec()))
}

#[derive(Parser, Debug)]
#[command(version)]
struct Cli {
    /// Path to the configuration file
    #[arg(short = 'f', long = "config-file", default_value = "proton-deez.toml")]
    config_file: PathBuf,
    /// Name of the game to run
    game: String,
}

struct Listener(PathBuf, UnixListener);

impl Listener {
    fn new(socket_path: PathBuf) -> Result<Self> {
        if socket_path.exists() {
            fs::remove_file(&socket_path)?;
        }

        let stream = UnixListener::bind(&socket_path).map_err(|error| Error::SocketBind {
            socket_path: socket_path.clone(),
            error,
        })?;

        Ok(Self(socket_path, stream))
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

// Write the game configuration to the IPC socket.
fn write_ipc(config: &Game) -> Result<()> {
    let socket_path = socket_path(config.app_id);

    info!("Listening on {socket_path:?}");
    let stream = Listener::new(socket_path)?;

    // TODO implement a timeout.
    // Currently, If the game doesn't pick up the configuration, we wait forever.
    let mut client = stream.1.incoming().next().unwrap()?;
    info!("Client connected, sending configuration");
    debug!("{config:?}");
    client.write_all(toml::to_string(config)?.as_bytes())?;
    info!("Done");

    Ok(())
}

// Run the selected game from Steam, detour its execution to inject our goodies.
fn run_detour() -> Result<()> {
    let args = Cli::parse();

    let mut buf = String::new();
    File::open(args.config_file)?.read_to_string(&mut buf)?;

    let mut config: DeezIpc = toml::from_str(&buf)?;
    let Some(game) = config.game.remove(&args.game) else {
        return Err(Error::GameNotFound(args.game));
    };

    debug!("Running detour `{}` for app_id {}", args.game, game.app_id);
    let app_id = game.app_id.to_string();

    // Write the configuration in a separate thread.
    let socket_thread = thread::spawn(move || write_ipc(&game));

    // Spawn the game from Steam.
    Command::new("steam")
        .arg("-applaunch")
        .arg(app_id)
        .spawn()
        .map_err(Error::CommandSpawn)?
        .wait()
        .map_err(Error::CommandWait)?;

    // Wait for the socket to be done transmitting and exit.
    socket_thread
        .join()
        .map_err(|e| Error::Join(format!("{e:?}")))??;

    Ok(())
}

fn main() -> Result<()> {
    match env::var("SteamAppId")
        .ok()
        .and_then(|app_id| app_id.parse::<u32>().ok())
    {
        Some(app_id) => {
            CombinedLogger::init(vec![
                TermLogger::new(
                    LevelFilter::Debug,
                    Config::default(),
                    TerminalMode::Mixed,
                    ColorChoice::Auto,
                ),
                WriteLogger::new(
                    LevelFilter::Debug,
                    Config::default(),
                    OpenOptions::new()
                        .write(true)
                        .create(true)
                        .truncate(true)
                        .open(format!(
                            "{}/proton-deez.{}.log",
                            env::var("HOME").unwrap(),
                            app_id
                        ))?,
                ),
            ])
            .unwrap();

            run_game(app_id).inspect_err(|e| error!("{e}"))
        }
        None => {
            TermLogger::init(
                LevelFilter::Debug,
                Config::default(),
                TerminalMode::Mixed,
                ColorChoice::Auto,
            )
            .unwrap();

            run_detour().inspect_err(|e| error!("{e}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ipc() {
        let ipc = toml::from_str::<DeezIpc>(
            r#"
            app_id = 374320
            exec = [ "/tmp/foo.exe", "hello", "world" ]
            cwd = "/tmp"
            [env]
            foo = "BAR"
            "#,
        );

        println!("{ipc:#?}");
    }
}
