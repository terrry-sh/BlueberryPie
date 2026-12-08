use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: applepie-functional-worker REQUEST RESULT");
        std::process::exit(2);
    }
    if let Err(error) = applepie_functional::run_files(Path::new(&args[1]), Path::new(&args[2])) {
        eprintln!("functional worker: {error}");
        std::process::exit(1);
    }
}
