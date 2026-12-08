//! Event Horizon's Lua runtime: one built-in host mod that runs Lua mods from `.hmod` packages
//! (sandboxed Luau) on the mod API
#![forbid(unsafe_code)]
mod assets;
#[cfg(test)]
mod assets_tests;
mod attachments;
#[cfg(test)]
mod attachments_tests;
mod behavior;
mod behavior_actions;
#[cfg(test)]
mod behavior_tests;
#[cfg(test)]
mod block_state_tests;
pub mod budget;
pub mod builtin;
pub mod command_guard;
#[cfg(test)]
mod command_guard_tests;
pub mod commands;
pub mod console;
mod data_maps;
#[cfg(test)]
mod data_maps_tests;
pub mod declare;
pub mod dev_lua;
mod disconnect;
pub mod discover;
#[cfg(test)]
mod discover_tests;
pub mod dispatch;
pub mod display;
pub mod enabled;
#[cfg(test)]
mod enabled_tests;
#[cfg(test)]
mod entity_tests;
mod fingerprint;
#[cfg(test)]
mod fluid_tests;
pub mod generated;
mod goal;
mod goal_actions;
mod goal_budget;
#[cfg(test)]
mod goal_tests;
pub mod handles;
pub mod hlua;
#[cfg(test)]
mod hlua_tests;
pub mod host;
pub mod hostcall;
mod load_order;
mod loot_lua;
#[cfg(test)]
mod loot_lua_tests;
mod manifest;
#[cfg(test)]
mod manifest_tests;
#[cfg(test)]
mod menu_tests;
mod mob_turn;
mod nbt_merge;
#[cfg(test)]
mod nbt_merge_tests;
pub mod package;
pub use dev_lua::{DevInspectHandler, register_dev_inspect};
pub mod powers;
pub mod profile;
pub mod provider;
pub mod quarantine;
pub mod ratelimit;
pub mod reload;
#[cfg(test)]
mod reload_tests;
mod setting_api;
#[cfg(test)]
mod setting_api_tests;
pub mod settings;
#[cfg(test)]
mod settings_tests;
#[cfg(test)]
mod stack_args_tests;
pub mod stacks;
pub mod state;
#[cfg(test)]
mod swap_tests;
mod tags_lua;
mod volumes;
