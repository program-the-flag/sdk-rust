#[path = "controller-build-your-bot.rs"]
mod controller;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    program_the_flag_sdk::runner::run(controller::Bot).await
}
