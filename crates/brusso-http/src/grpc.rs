//! gRPC calls made from descriptions loaded at run time: from `.proto` files or
//! from the server's reflection service.

use std::path::{Path, PathBuf};

use hyper_util::rt::TokioIo;
use prost::Message as _;
use prost_reflect::{
    DescriptorPool, DynamicMessage, MessageDescriptor, MethodDescriptor, SerializeOptions,
};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio_stream::wrappers::UnboundedReceiverStream;
use tonic::codec::{Codec, DecodeBuf, Decoder, EncodeBuf, Encoder};
use tonic::metadata::{KeyAndValueRef, MetadataKey, MetadataMap, MetadataValue};
use tonic::transport::{Channel, Endpoint};
use tonic::{Request, Status, Streaming};

use crate::socket::SocketCommand;
use crate::Client;

/// Reads `file` and what it imports. Imports are looked up beside the file and
/// in `include`.
pub fn load_proto(file: &Path, include: &[PathBuf]) -> Result<DescriptorPool, String> {
    let mut folders: Vec<PathBuf> = file.parent().map(Path::to_path_buf).into_iter().collect();
    folders.extend_from_slice(include);
    let set = protox::compile([file], folders).map_err(|e| e.to_string())?;
    DescriptorPool::from_file_descriptor_set(set).map_err(|e| e.to_string())
}

/// `/package.Service/Method` for `method`.
pub fn method_path(method: &MethodDescriptor) -> String {
    format!("/{}/{}", method.parent_service().full_name(), method.name())
}

/// Every method of every service, in order.
pub fn methods(pool: &DescriptorPool) -> Vec<MethodDescriptor> {
    pool.services()
        .filter(|service| !service.full_name().starts_with("grpc.reflection."))
        .flat_map(|service| service.methods().collect::<Vec<_>>())
        .collect()
}

pub fn find_method(pool: &DescriptorPool, path: &str) -> Option<MethodDescriptor> {
    let path = path.trim_start_matches('/');
    methods(pool)
        .into_iter()
        .find(|method| method_path(method).trim_start_matches('/') == path)
}

/// `unary`, `server-streaming`, `client-streaming` or `bidi-streaming`.
pub fn method_type(method: &MethodDescriptor) -> &'static str {
    match (method.is_client_streaming(), method.is_server_streaming()) {
        (false, false) => "unary",
        (false, true) => "server-streaming",
        (true, false) => "client-streaming",
        (true, true) => "bidi-streaming",
    }
}

fn json(message: &DynamicMessage) -> String {
    let options = SerializeOptions::new().skip_default_fields(false);
    let mut out = Vec::new();
    let mut serializer = serde_json::Serializer::pretty(&mut out);
    match message.serialize_with_options(&mut serializer, &options) {
        Ok(()) => String::from_utf8_lossy(&out).into_owned(),
        Err(error) => format!("cannot show this message: {error}"),
    }
}

/// A message of this type with every plain field at its default, to start from.
pub fn template(message: &MessageDescriptor) -> String {
    json(&DynamicMessage::new(message.clone()))
}

fn from_json(descriptor: MessageDescriptor, text: &str) -> Result<DynamicMessage, String> {
    let text = if text.trim().is_empty() { "{}" } else { text };
    let mut deserializer = serde_json::Deserializer::from_str(text);
    let message =
        DynamicMessage::deserialize(descriptor, &mut deserializer).map_err(|e| e.to_string())?;
    deserializer.end().map_err(|e| e.to_string())?;
    Ok(message)
}

/// Encodes and decodes messages of types known only at run time.
pub struct DynamicCodec(MessageDescriptor);

impl DynamicCodec {
    /// `decoded` is the type of what arrives.
    pub fn new(decoded: MessageDescriptor) -> Self {
        DynamicCodec(decoded)
    }
}

pub struct DynamicEncoder;

pub struct DynamicDecoder(MessageDescriptor);

impl Encoder for DynamicEncoder {
    type Item = DynamicMessage;
    type Error = Status;

    fn encode(&mut self, item: DynamicMessage, to: &mut EncodeBuf<'_>) -> Result<(), Status> {
        item.encode(to).map_err(|e| Status::internal(e.to_string()))
    }
}

impl Decoder for DynamicDecoder {
    type Item = DynamicMessage;
    type Error = Status;

    fn decode(&mut self, from: &mut DecodeBuf<'_>) -> Result<Option<DynamicMessage>, Status> {
        let mut message = DynamicMessage::new(self.0.clone());
        message
            .merge(from)
            .map_err(|e| Status::internal(e.to_string()))?;
        Ok(Some(message))
    }
}

impl Codec for DynamicCodec {
    type Encode = DynamicMessage;
    type Decode = DynamicMessage;
    type Encoder = DynamicEncoder;
    type Decoder = DynamicDecoder;

    fn encoder(&mut self) -> DynamicEncoder {
        DynamicEncoder
    }

    fn decoder(&mut self) -> DynamicDecoder {
        DynamicDecoder(self.0.clone())
    }
}

/// `grpc://` and `http://` are plain text, `grpcs://` and `https://` use TLS.
/// An address with no scheme is plain text. The proxy, client certificate and
/// TLS settings are those of `client`.
async fn connect(client: &Client, url: &str) -> Result<Channel, String> {
    let (scheme, rest) = url.trim().split_once("://").unwrap_or(("grpc", url.trim()));
    let tls = match scheme.to_ascii_lowercase().as_str() {
        "grpc" | "http" => false,
        "grpcs" | "https" => true,
        other => return Err(format!("`{other}://` is not a gRPC address")),
    };
    let scheme = if tls { "https" } else { "http" };
    let address = format!("{scheme}://{rest}");
    let parsed = url::Url::parse(&address).map_err(|e| format!("{url}: {e}"))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| format!("{url}: no host"))?
        .to_string();
    let port = parsed.port_or_known_default().unwrap_or(80);
    let route = client.route(&parsed, &["h2"]).map_err(|e| e.to_string())?;
    // TLS is the route's job, so the transport below is told it is plain; the
    // requests still name the real scheme.
    let origin = address.parse().map_err(|e| format!("{url}: {e}"))?;
    let endpoint = Endpoint::from_shared(format!("http://{rest}"))
        .map_err(|e| format!("{url}: {e}"))?
        .origin(origin);
    let connector = tower::service_fn(move |_| {
        let (route, host) = (route.clone(), host.clone());
        async move { route.open(&host, port).await.map(TokioIo::new) }
    });
    endpoint
        .connect_with_connector(connector)
        .await
        .map_err(|e| describe(&e))
}

fn describe(error: &dyn std::error::Error) -> String {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    message
}

fn metadata_map(pairs: &[(String, String)]) -> Result<MetadataMap, String> {
    let mut map = MetadataMap::new();
    for (name, value) in pairs {
        let lower = name.to_ascii_lowercase();
        // These belong to the transport.
        if matches!(
            lower.as_str(),
            "content-type" | "te" | "host" | "user-agent"
        ) {
            continue;
        }
        let key = MetadataKey::from_bytes(lower.as_bytes())
            .map_err(|_| format!("`{name}` cannot be a metadata key"))?;
        let value = MetadataValue::try_from(value.as_str())
            .map_err(|_| format!("the value of `{name}` cannot be sent"))?;
        map.append(key, value);
    }
    Ok(map)
}

fn pairs(map: &MetadataMap) -> Vec<(String, String)> {
    map.iter()
        .map(|entry| match entry {
            KeyAndValueRef::Ascii(key, value) => (
                key.to_string(),
                value.to_str().unwrap_or_default().to_string(),
            ),
            KeyAndValueRef::Binary(key, _) => (key.to_string(), "(binary)".to_string()),
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GrpcEvent {
    /// The server's headers arrived.
    Opened {
        metadata: Vec<(String, String)>,
    },
    Sent(String),
    /// A message that does not fit was left out; the stream goes on.
    Rejected(String),
    Received(String),
    /// The call's status. Nothing follows.
    Finished {
        code: i32,
        name: String,
        message: String,
        metadata: Vec<(String, String)>,
    },
    /// The call could not be made. Nothing follows.
    Failed(String),
}

fn finished(status: &Status) -> GrpcEvent {
    GrpcEvent::Finished {
        code: status.code() as i32,
        name: format!("{:?}", status.code()),
        message: status.message().to_string(),
        metadata: pairs(status.metadata()),
    }
}

async fn next(
    inbound: &mut Option<Streaming<DynamicMessage>>,
) -> Result<Option<DynamicMessage>, Status> {
    match inbound {
        Some(stream) => stream.message().await,
        None => std::future::pending().await,
    }
}

/// Makes one call. `Send` gives a message as JSON; `Close` says that no more
/// follow, which a method taking one message does by itself after it. The call
/// is abandoned when `commands` has no sender left.
pub async fn call(
    client: &Client,
    url: &str,
    method: MethodDescriptor,
    metadata: &[(String, String)],
    mut commands: UnboundedReceiver<SocketCommand>,
    mut report: impl FnMut(GrpcEvent),
) {
    let metadata = match metadata_map(metadata) {
        Ok(metadata) => metadata,
        Err(error) => return report(GrpcEvent::Failed(error)),
    };
    let path = match method_path(&method).parse() {
        Ok(path) => path,
        Err(error) => return report(GrpcEvent::Failed(format!("{error}"))),
    };
    let channel = match connect(client, url).await {
        Ok(channel) => channel,
        Err(error) => return report(GrpcEvent::Failed(error)),
    };
    let mut grpc = tonic::client::Grpc::new(channel);
    if let Err(error) = grpc.ready().await {
        return report(GrpcEvent::Failed(describe(&error)));
    }
    let (sender, receiver) = unbounded_channel();
    let mut sender: Option<UnboundedSender<DynamicMessage>> = Some(sender);
    let mut request = Request::new(UnboundedReceiverStream::new(receiver));
    *request.metadata_mut() = metadata;
    // On the wire all four kinds of method are streams.
    let response = grpc.streaming(request, path, DynamicCodec::new(method.output()));
    tokio::pin!(response);
    let mut inbound = None;
    loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(SocketCommand::Send(text)) => {
                    let Some(open) = &sender else {
                        continue;
                    };
                    match from_json(method.input(), &text) {
                        Ok(message) => {
                            let shown = json(&message);
                            if open.send(message).is_ok() {
                                report(GrpcEvent::Sent(shown));
                            }
                            if !method.is_client_streaming() {
                                sender = None;
                            }
                        }
                        Err(error) => {
                            let error = format!("the message does not fit: {error}");
                            // A unary call is over; a stream goes on.
                            if !method.is_client_streaming() {
                                return report(GrpcEvent::Failed(error));
                            }
                            report(GrpcEvent::Rejected(error));
                        }
                    }
                }
                Some(SocketCommand::Close) => sender = None,
                None => return,
            },
            answered = &mut response, if inbound.is_none() => match answered {
                Ok(answer) => {
                    report(GrpcEvent::Opened { metadata: pairs(answer.metadata()) });
                    inbound = Some(answer.into_inner());
                }
                Err(status) => return report(finished(&status)),
            },
            message = next(&mut inbound) => match message {
                Ok(Some(message)) => report(GrpcEvent::Received(json(&message))),
                Ok(None) => {
                    let trailers = match &mut inbound {
                        Some(stream) => stream.trailers().await.ok().flatten(),
                        None => None,
                    };
                    return report(GrpcEvent::Finished {
                        code: 0,
                        name: "Ok".to_string(),
                        message: String::new(),
                        metadata: trailers.map(|t| pairs(&t)).unwrap_or_default(),
                    });
                }
                Err(status) => return report(finished(&status)),
            },
        }
    }
}

/// Asks the server's reflection service (v1) what it offers.
pub async fn reflect(
    client: &Client,
    url: &str,
    metadata: &[(String, String)],
) -> Result<DescriptorPool, String> {
    use tonic_reflection::pb::v1::server_reflection_client::ServerReflectionClient;
    use tonic_reflection::pb::v1::server_reflection_request::MessageRequest;
    use tonic_reflection::pb::v1::server_reflection_response::MessageResponse;
    use tonic_reflection::pb::v1::ServerReflectionRequest;

    let channel = connect(client, url).await?;
    let mut client = ServerReflectionClient::new(channel);
    let (sender, receiver) = unbounded_channel();
    let ask = |message: MessageRequest| {
        sender
            .send(ServerReflectionRequest {
                host: String::new(),
                message_request: Some(message),
            })
            .map_err(|_| "the reflection stream closed".to_string())
    };
    ask(MessageRequest::ListServices(String::new()))?;
    let mut request = Request::new(UnboundedReceiverStream::new(receiver));
    *request.metadata_mut() = metadata_map(metadata)?;
    let explain = |status: Status| format!("reflection: {:?} {}", status.code(), status.message());
    let mut answers = client
        .server_reflection_info(request)
        .await
        .map_err(explain)?
        .into_inner();

    let mut files = std::collections::BTreeMap::new();
    let mut waiting = 1u32;
    let mut asked = std::collections::BTreeSet::new();
    while waiting > 0 {
        let answer = answers
            .message()
            .await
            .map_err(explain)?
            .ok_or("reflection ended early")?;
        waiting -= 1;
        match answer.message_response {
            Some(MessageResponse::ListServicesResponse(list)) => {
                for service in list.service {
                    ask(MessageRequest::FileContainingSymbol(service.name))?;
                    waiting += 1;
                }
            }
            Some(MessageResponse::FileDescriptorResponse(response)) => {
                for bytes in response.file_descriptor_proto {
                    let file = prost_types::FileDescriptorProto::decode(bytes.as_ref())
                        .map_err(|e| e.to_string())?;
                    files.insert(file.name().to_string(), file);
                }
            }
            Some(MessageResponse::ErrorResponse(error)) => {
                return Err(format!("reflection: {}", error.error_message));
            }
            _ => return Err("reflection: an answer that was not asked for".to_string()),
        }
        if waiting == 0 {
            // Imports the server did not send along.
            let missing: Vec<String> = files
                .values()
                .flat_map(|f| f.dependency.iter())
                .filter(|name| !files.contains_key(*name) && !asked.contains(*name))
                .cloned()
                .collect();
            for name in missing {
                if asked.insert(name.clone()) {
                    ask(MessageRequest::FileByFilename(name))?;
                    waiting += 1;
                }
            }
        }
    }
    let set = prost_types::FileDescriptorSet {
        file: files.into_values().collect(),
    };
    DescriptorPool::from_file_descriptor_set(set).map_err(|e| e.to_string())
}
