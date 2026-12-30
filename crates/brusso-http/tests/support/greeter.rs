//! A small gRPC server with reflection, for the tests and for trying by hand.

use std::convert::Infallible;
use std::path::Path;
use std::task::{Context, Poll};

use brusso_http::grpc::{self, DynamicCodec};
use prost_reflect::{DescriptorPool, DynamicMessage, MethodDescriptor, Value};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_stream::wrappers::{ReceiverStream, TcpListenerStream};
use tonic::codegen::{http, BoxFuture, Service};
use tonic::server::{NamedService, StreamingService};
use tonic::{Request, Response, Status, Streaming};

pub fn pool() -> DescriptorPool {
    let proto = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/grpc/hello.proto");
    grpc::load_proto(&proto, &[]).expect("the test proto")
}

fn reply(method: &MethodDescriptor, text: String) -> DynamicMessage {
    let mut message = DynamicMessage::new(method.output());
    message.set_field_by_name("message", Value::String(text));
    message
}

fn name_of(message: &DynamicMessage) -> String {
    message
        .get_field_by_name("name")
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// Every method handled as a stream, which is what it is on the wire.
struct Handler(MethodDescriptor);

impl StreamingService<DynamicMessage> for Handler {
    type Response = DynamicMessage;
    type ResponseStream = ReceiverStream<Result<DynamicMessage, Status>>;
    type Future = BoxFuture<Response<Self::ResponseStream>, Status>;

    fn call(&mut self, request: Request<Streaming<DynamicMessage>>) -> Self::Future {
        let method = self.0.clone();
        Box::pin(async move {
            let who = request
                .metadata()
                .get("x-who")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let mut incoming = request.into_inner();
            if method.name() == "Fail" {
                return Err(Status::not_found("no such user"));
            }
            let (send, receive) = mpsc::channel(8);
            tokio::spawn(async move {
                let mut names = Vec::new();
                while let Ok(Some(message)) = incoming.message().await {
                    let name = name_of(&message);
                    match method.name() {
                        "SayHello" => {
                            let from = who.as_deref().unwrap_or("server");
                            let text = format!("Salom, {name}! ({from})");
                            let _ = send.send(Ok(reply(&method, text))).await;
                        }
                        "ListHellos" => {
                            for i in 1..=3 {
                                let text = format!("Salom {i}, {name}");
                                let _ = send.send(Ok(reply(&method, text))).await;
                            }
                        }
                        "Chat" => {
                            let text = format!("echo {name}");
                            let _ = send.send(Ok(reply(&method, text))).await;
                        }
                        _ => names.push(name),
                    }
                }
                if method.name() == "Collect" {
                    let _ = send.send(Ok(reply(&method, names.join(", ")))).await;
                }
            });
            Ok(Response::new(ReceiverStream::new(receive)))
        })
    }
}

#[derive(Clone)]
struct Greeter(DescriptorPool);

impl NamedService for Greeter {
    const NAME: &'static str = "test.Greeter";
}

impl Service<http::Request<tonic::body::Body>> for Greeter {
    type Response = http::Response<tonic::body::Body>;
    type Error = Infallible;
    type Future = BoxFuture<Self::Response, Infallible>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: http::Request<tonic::body::Body>) -> Self::Future {
        let method = grpc::find_method(&self.0, request.uri().path());
        Box::pin(async move {
            let Some(method) = method else {
                return Ok(Status::unimplemented("no such method").into_http());
            };
            let codec = DynamicCodec::new(method.input());
            let mut grpc = tonic::server::Grpc::new(codec);
            Ok(grpc.streaming(Handler(method), request).await)
        })
    }
}

/// Serves until the program ends. Returns the port.
pub async fn serve(address: &str) -> u16 {
    let listener = TcpListener::bind(address).await.expect("a free port");
    let port = listener.local_addr().unwrap().port();
    let pool = pool();
    let set = prost_types::FileDescriptorSet {
        file: pool.file_descriptor_protos().cloned().collect::<Vec<_>>(),
    };
    let reflection = tonic_reflection::server::Builder::configure()
        .register_file_descriptor_set(set)
        .build_v1()
        .unwrap();
    let router = tonic::transport::Server::builder()
        .add_service(reflection)
        .add_service(Greeter(pool));
    tokio::spawn(router.serve_with_incoming(TcpListenerStream::new(listener)));
    port
}
