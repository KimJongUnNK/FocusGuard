//! Focus Guard: Fokus-Modus mit Seitensperre und Handy-Erkennung.

pub mod alarm;
pub mod apps;
pub mod awake;
pub mod blocker;
pub mod blockpage;
pub mod browser_lock;
pub mod camera;
pub mod certs;
pub mod clock;
pub mod config;
pub mod controller;
pub mod detector;
pub mod install;
pub mod installed;
pub mod paths;
pub mod platform;
pub mod selftest;
pub mod schedule;
pub mod session;
pub mod stats;
pub mod timefmt;
pub mod tray;
pub mod tracker;
pub mod learn;
#[cfg(target_os = "macos")]
pub mod macos;
pub mod mega;
pub mod ui;
pub mod update;
mod testutil;
