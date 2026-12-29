use anyhow::{anyhow, Result};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{ClientConfig, DigitallySignedStruct, ServerConfig, SignatureScheme};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_rustls::server::TlsStream;

#[derive(Debug)]
pub struct AcceptAnyServer {
    provider: CryptoProvider,
}

impl AcceptAnyServer {
    pub fn new(provider: CryptoProvider) -> Arc<Self> {
        Arc::new(Self { provider })
    }
}

impl ServerCertVerifier for AcceptAnyServer {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[derive(Debug)]
pub struct AcceptAnyClient {
    provider: CryptoProvider,
}

impl AcceptAnyClient {
    pub fn new(provider: CryptoProvider) -> Arc<Self> {
        Arc::new(Self { provider })
    }
}

impl ClientCertVerifier for AcceptAnyClient {
    fn root_hint_subjects(&self) -> &[rustls::DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> std::result::Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// The compact link, chosen during the TLS handshake. Builds that do not know it, or know
/// another version of its format, use the JSON messages of `protocol`. A test in `link`
/// fails when the format changes. Raise the number then.
pub const LINK: &[u8] = b"s2";
const MESSAGES: &[u8] = b"j";

/// A link can stay silent for hours, so the system checks now and then that it still works.
pub fn keep_open(tcp: &TcpStream) {
    let keepalive = socket2::TcpKeepalive::new().with_time(Duration::from_secs(900)).with_interval(Duration::from_secs(30));
    if let Err(error) = tcp.set_nodelay(true).and_then(|()| socket2::SockRef::from(tcp).set_tcp_keepalive(&keepalive)) {
        log::debug!("sync: could not set socket options: {error}");
    }
}

pub fn crypto_provider() -> CryptoProvider {
    rustls::crypto::ring::default_provider()
}

pub fn server_config(
    cert: CertificateDer<'static>,
    key: PrivatePkcs8KeyDer<'static>,
) -> Result<Arc<ServerConfig>> {
    let provider = crypto_provider();
    let mut config = ServerConfig::builder_with_provider(provider.clone().into())
        .with_safe_default_protocol_versions()
        .map_err(|e| anyhow!("tls protocol setup failed: {e}"))?
        .with_client_cert_verifier(AcceptAnyClient::new(provider))
        .with_single_cert(vec![cert], PrivateKeyDer::Pkcs8(key))
        .map_err(|e| anyhow!("tls server certificate rejected: {e}"))?;
    config.alpn_protocols = vec![LINK.to_vec(), MESSAGES.to_vec()];
    config.send_tls13_tickets = 1;
    Ok(Arc::new(config))
}

pub fn client_config(
    cert: CertificateDer<'static>,
    key: PrivatePkcs8KeyDer<'static>,
) -> Result<Arc<ClientConfig>> {
    let provider = crypto_provider();
    let config = ClientConfig::builder_with_provider(provider.clone().into())
        .with_safe_default_protocol_versions()
        .map_err(|e| anyhow!("tls protocol setup failed: {e}"))?
        .dangerous()
        .with_custom_certificate_verifier(AcceptAnyServer::new(provider))
        .with_client_auth_cert(vec![cert], PrivateKeyDer::Pkcs8(key))
        .map_err(|e| anyhow!("tls client certificate rejected: {e}"))?;
    Ok(Arc::new(config))
}

/// Offers the link. Keep the result: it holds the sessions that later connections resume.
pub fn link_client_config(cert: CertificateDer<'static>, key: PrivatePkcs8KeyDer<'static>) -> Result<Arc<ClientConfig>> {
    let mut config = Arc::unwrap_or_clone(client_config(cert, key)?);
    config.alpn_protocols = vec![LINK.to_vec(), MESSAGES.to_vec()];
    // The certificate pin says who answers. The name would only be readable on the network.
    config.enable_sni = false;
    Ok(Arc::new(config))
}

pub fn peer_fingerprint(certs: &[CertificateDer<'_>]) -> Result<String> {
    let leaf = certs
        .first()
        .ok_or_else(|| anyhow!("peer presented no certificate"))?;
    Ok(super::identity::fingerprint_of(leaf.as_ref()))
}

pub fn server_name_for(uuid: &str) -> ServerName<'static> {
    ServerName::try_from(uuid.to_string())
        .unwrap_or_else(|_| ServerName::try_from("verenu.local".to_string()).expect("static name"))
}

pub fn tls_connector(config: Arc<ClientConfig>) -> tokio_rustls::TlsConnector {
    config.into()
}

pub async fn accept_with_timeout(
    acceptor: &tokio_rustls::TlsAcceptor,
    tcp: TcpStream,
    timeout: Duration,
) -> Result<TlsStream<TcpStream>> {
    tokio::time::timeout(timeout, acceptor.accept(tcp))
        .await
        .map_err(|_| anyhow!("TLS handshake timed out"))?
        .map_err(|e| anyhow!("TLS handshake failed: {e}"))
}
