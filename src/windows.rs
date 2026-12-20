//! Windows 系统宿主、工作台协议与账号缓存，由面板和无界面执行线程共用。
pub mod account;
mod audio;
pub mod bridge;
pub mod config;
pub mod desktop;
mod devices;
pub mod flow;
mod interaction;
pub mod keys;
pub mod model_profile;
pub mod next;
mod ocr;
mod pictures;
mod progress;
pub mod state_store;
mod system_steps;
pub mod trigger;
mod win_actions;
