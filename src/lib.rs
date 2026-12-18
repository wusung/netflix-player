#![recursion_limit = "256"]
//! nfplay library: CDM host, Netflix MSL client, fMP4 handling, playback.

pub mod app_window;
pub mod atempo;
pub mod audio;
pub mod bench;
pub mod browse;
pub mod browse_details;
pub mod browse_home;
pub mod browse_nav;
pub mod browse_profile;
pub mod browse_relogin;
pub mod browse_scroll;
pub mod browse_services;
pub mod catalog;
pub mod catalog_cache;
pub mod catalog_gql;
pub mod catalog_pinot;
pub mod cdm;
pub mod context_menu;
pub mod disney_auth;
pub mod disney_catalog;
pub mod disney_play;
pub mod engine;
pub mod events;
pub mod ffdec;
pub mod fsperm;
pub mod gpu_select;
pub mod hls;
pub mod interrupt;
pub mod migrate;
pub mod mp4;
pub mod msl;
pub mod netdelay;
pub mod netflix;
pub mod netinject;
pub mod nfsource;
pub mod player_bar;
pub mod player_menu;
pub mod player_next;
pub mod player_skip;
pub mod playreport;
pub mod poster;
pub mod seek_index;
pub mod service;
pub mod settings;
pub mod subs;
pub mod subs_render;
pub mod subs_twterms;
pub mod svcconfig;
pub mod testcontent;
pub mod theme;
pub mod ui;
pub mod userenv;
pub mod video_out;
pub mod youtube_bg;
pub mod youtube_jsc;
pub mod youtube_sabr;

#[cfg(not(windows))]
#[allow(non_camel_case_types, non_snake_case, non_upper_case_globals, dead_code, unnecessary_transmutes, clippy::all)]
pub(crate) mod av_sys {
    include!(concat!(env!("OUT_DIR"), "/av.rs"));
}

use std::path::PathBuf;

pub const DEFAULT_CDM: &str =
    "/opt/google/chrome/WidevineCdm/_platform_specific/linux_x64/libwidevinecdm.so";

/// CDM private state directory (device certificate).
/// `$XDG_DATA_HOME/omniplay/cdm`; the first call may move the old directory (see `migrate`).
/// Fake data mode (`--fake`, `test-*`): `$XDG_DATA_HOME/omniplay/fake/cdm` (REQ-CLI-063).
pub fn storage_dir() -> PathBuf {
    userenv::state_dirs().data.join("cdm")
}
