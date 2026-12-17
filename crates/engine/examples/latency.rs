//! 仅测同一进程内的编译和内存宿主调用，用于发现回归。无真实桌面 I/O。
use quicker_engine::{Engine, MemoryHost, Options, Program};
use std::{hint::black_box, time::Instant};
fn main() {
    let source = include_str!("clean-lines.json");
    let start = Instant::now();
    let mut engine = Engine::new();
    engine
        .register("demo", Program::compile(source).unwrap())
        .unwrap();
    engine.check("demo", false).unwrap();
    let compile = start.elapsed();
    let options = Options::default();
    let mut host = MemoryHost {
        selection: Some("  Alpha \r\n\n Beta\n Alpha \n".into()),
        ..Default::default()
    };
    let start = Instant::now();
    let first = engine.run("demo", &options, &mut host).unwrap();
    let cold = start.elapsed();
    assert_eq!(first.return_value, "Alpha\r\nBeta");
    let mut times = Vec::with_capacity(5000);
    for _ in 0..5000 {
        let start = Instant::now();
        let result = engine.run("demo", &options, &mut host).unwrap();
        times.push(start.elapsed());
        black_box(result);
    }
    times.sort_unstable();
    println!(
        "编译与预检 {compile:?}，首次运行 {cold:?}，{} 步，5000 次热运行 p50 {:?}，p95 {:?}",
        first.steps, times[2499], times[4749]
    );
}
