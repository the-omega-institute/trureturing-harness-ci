#[path = "../benchmark_round/mod.rs"]
mod benchmark_round;

fn main() {
    if let Err(error) = benchmark_round::run() {
        eprintln!("scoped benchmark: {error}");
        std::process::exit(2);
    }
}
