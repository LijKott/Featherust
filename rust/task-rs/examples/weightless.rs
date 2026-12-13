//! Test binary: the front door with task and lane run in process.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dispatch = |cmd: &str, rest: &[String]| -> Option<i32> {
        let mut argv = vec![cmd.to_string()];
        argv.extend_from_slice(rest);
        match cmd {
            "task" => Some(task_rs::port::cli::main(&argv)),
            "lane" => Some(lane_rs::port::cli::main(&argv)),
            _ => None,
        }
    };
    std::process::exit(task_rs::port::front::main(&args, &dispatch));
}
