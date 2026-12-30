//! `cargo run --example grpc_server` serves the test service on port 50051.

#[path = "../tests/support/greeter.rs"]
mod greeter;

#[tokio::main]
async fn main() {
    let port = greeter::serve("127.0.0.1:50051").await;
    println!("gRPC test server on grpc://127.0.0.1:{port}");
    std::future::pending::<()>().await;
}
