Proton _what_?

# proton-deez

A Steam wrapper for modifying how games are run via Proton.

On Steam with Proton, it is exceedingly difficult to run different programs and mods, or even adding one-shot environment variables, while preserving most of the magic that Proton does to make games run correctly. As a result, running mods or different patches of a game is an exercise in frustration management.

This program hopes to fix that by letting Steam itself start the game, and then changing _as little as possible_ in its running environment.

## Quickstart

1. Install `proton-deez`:
    ```sh
    cargo install --git https://github.com/veeenu/proton-deez
    ```
    Make sure that `cargo` installs the binary somewhere on your `$PATH`.
2. Create the configuration for your game:
    ```sh
    cat >proton-deez.toml <<END
    # This is an exhaustive example configuration.

    # Dark Souls III Practice Tool
    [game."DarkSoulsIII"]
    app_id = 374320
    exec = ["DarkSoulsIII.exe"]
    cwd = "/home/andrea/Games/Patches/DARK SOULS III 1.08/Game"

    [game."DarkSoulsIII".env]
    DOLL_SKIP = "consistent"
    WINEDLLOVERRIDES="dinput8=n,b"

    # Dark Souls III Archipelago
    [game."DarkSoulsIIIArchipelago"]
    app_id = 374320
    exec = ["modengine2_launcher.exe", "-t", "ds3", "-p", "./DarkSoulsIII.exe", "-c", "./config_darksouls3.toml"]
    cwd = "/home/andrea/Games/Patches/DARK SOULS III 1.15-archipelago/Game"
    END
    ```
3. Set your [game launch options](https://help.steampowered.com/en/faqs/view/7D01-D2DD-D75E-2955) to:
    ```
    proton-deez %command%
    ```
    Note that, with this, if you start the game by clicking "Play" on Steam, `proton-deez` will just pass it through and make no modifications. You should also be able to keep whichever other wrapper you want, such as mangohud or gamescope, just make sure `proton-deez` is the outermost wrapper and `%command%` is last.
4. Run `proton-deez`, telling it what configuration and game you want to run.
    ```sh
    proton-deez -f proton-deez.toml DarkSoulsIIIArchipelago
    ```

## How does it work?

The program is a single binary with two functions: one client/wrapper and one server.

### Configuration server

If `proton-deez` is started from the command line or from a `.desktop` file, it will read the specified game from the configuration file, write it to an IPC socket at `/tmp/proton-deez.{app_id}.sock`, spawn the game with the wrapper through Steam, and exit once the configuration has been read by the client counterpart.

### Steam wrapper

If `proton-deez` detects that the `SteamAppId` environment variable is set, it understands it is running inside of Steam via the launch options. It then connects to the IPC socket at `/tmp/proton-deez.{app_id}.sock`, reads a configuration, sets up the right command and replaces itself with that command. If the configuration socket is not readable, it means that the game was started from Steam and is thus run without modifications. A `~/proton-deez.{app_id}.log` file will be created.
