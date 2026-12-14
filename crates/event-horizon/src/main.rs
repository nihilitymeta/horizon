//! Event Horizon's game executable: the platform's game, started with Event Horizon's built-in
//! mods (the Lua host, which runs Lua mods from the game folder's Horizon mod packages).
#![forbid(unsafe_code)]

/// Identifies the executable as the game for launcher imports, as `horizon-official` does.
static GAME_IDENTITY: [u8; horizon_game::GAME_IDENTITY.len()] = horizon_game::GAME_IDENTITY;

/// The built-in mods with the developer tools on: the Lua host, then the tools.
const BUILT_WITH_DEV_TOOLS: &[mod_api::__private::native::BuiltMod] = &[
    event_horizon_lua::builtin::BUILT[0],
    event_horizon_dev_tools::BUILT[0],
];

fn main() {
    horizon_guest_stack::prepare_main();
    std::hint::black_box(&GAME_IDENTITY);
    horizon_mod_host::exit_if_compile_child();
    horizon_navigation::register();
    let startup = horizon_client::entry::prepare();
    // An Event Horizon server never lets a vanilla Java client join: its mods use menus, screens and
    // attachments a vanilla client cannot read.
    horizon_client::content_identity::require_horizon_clients();
    std::hint::black_box(&horizon_mod_package::holder::CAPABILITY);
    // Dev mods: `--dev-mod PATH` and legacy `--lua-mod PATH` (repeatable), then `EH_LUA_MODS`.
    let mut cli_dev_paths = startup.launch().context.dev_mods.clone();
    cli_dev_paths.extend(event_horizon_lua::builtin::flag_dev_paths(
        std::env::args_os().skip(1),
    ));
    let dev_paths = event_horizon_lua::builtin::dev_paths(
        cli_dev_paths,
        std::env::var_os("EH_LUA_MODS").as_deref(),
    );
    // A dedicated server is the server installation: a client-only Lua mod is not loaded there.
    let dedicated =
        startup.launch().installation_side() == horizon_mod_package::manifest::Side::Server;
    let lua = event_horizon_lua::builtin::builtin(
        &startup.launch().context.game_dir,
        &dev_paths,
        dedicated,
    );
    // The developer tools join the game only when asked for (`HORIZON_DEV_TOOLS=1` or
    // `horizon-ctl screen-reload` reads the screens and themes of the dev Lua mods again: the game
    // below this crate cannot name the script host, so this installs what republishes their content.
    horizon_client::declared_screen::install_content_republisher(Box::new(|only| {
        event_horizon_lua::reload::reloadable()
            .iter()
            .filter(|id| only.is_none_or(|want| want == id.as_str()))
            .filter_map(
                |id| match event_horizon_lua::reload::republish_content(id) {
                    Ok(None) => None,
                    Ok(Some(dir)) => Some(Ok(dir)),
                    Err(why) => Some(Err(format!("{id}: {why}"))),
                },
            )
            .collect()
    }));
    // `--dev-tools`): then their mod and its package are listed, and otherwise neither is.
    let mut mods = vec![lua.entry];
    let built = if event_horizon_dev_tools::requested(
        std::env::var_os(event_horizon_dev_tools::ENV).as_deref(),
        std::env::args_os(),
    ) {
        mods.extend(event_horizon_dev_tools::mods());
        BUILT_WITH_DEV_TOOLS
    } else {
        event_horizon_lua::builtin::BUILT
    };
    horizon_mod_host::main_with(mods, &[], built, startup);
}
