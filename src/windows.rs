//! Windows 系统宿主、工作台协议与账号缓存，由面板和无界面执行线程共用。
pub mod account;
pub mod config;
pub mod desktop;
pub mod flow;
pub mod keys;
pub mod next;
mod system_steps;
