//! Shared `rustls` client configuration built from [`TlsMode`].

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, ClientConfig, DigitallySignedStruct, Error, SignatureScheme};
use rustls_platform_verifier::Verifier;

use crate::{DriverError, TlsMode};

/// Builds a `rustls::ClientConfig` matching `mode`, or `None` when TLS is disabled.
///
/// `server_name` is validated only when TLS is enabled, so local Unix socket
/// paths with [`TlsMode::Disabled`] succeed.
///
/// # Errors
///
/// Returns [`DriverError::Tls`] when `server_name` is invalid for TLS or when
/// initialising the platform verifier or `rustls` builder fails.
pub fn client_config(
    mode: TlsMode,
    server_name: &str,
) -> Result<Option<Arc<ClientConfig>>, DriverError> {
    if mode == TlsMode::Disabled {
        return Ok(None);
    }
    ServerName::try_from(server_name)
        .map_err(|_| DriverError::Tls("invalid TLS server name".to_owned()))?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier: Arc<dyn ServerCertVerifier> = match mode {
        TlsMode::Disabled => return Ok(None),
        TlsMode::VerifyFull => Arc::new(platform_verifier(&provider)?),
        TlsMode::VerifyCa => Arc::new(ChainOnlyVerifier(Arc::new(platform_verifier(&provider)?))),
        TlsMode::InsecureSkipVerify => Arc::new(AcceptAnyVerifier(Arc::clone(&provider))),
    };
    let cfg = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| DriverError::Tls(e.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    Ok(Some(Arc::new(cfg)))
}

fn platform_verifier(provider: &Arc<CryptoProvider>) -> Result<Verifier, DriverError> {
    Verifier::new(Arc::clone(provider)).map_err(|e| DriverError::Tls(e.to_string()))
}

#[derive(Debug)]
struct ChainOnlyVerifier(Arc<dyn ServerCertVerifier>);

impl ServerCertVerifier for ChainOnlyVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        match self
            .0
            .verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
        {
            Err(Error::InvalidCertificate(
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
            )) => Ok(ServerCertVerified::assertion()),
            other => other,
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.0.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.0.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_verify_schemes()
    }
}

#[derive(Debug)]
struct AcceptAnyVerifier(Arc<CryptoProvider>);

impl ServerCertVerifier for AcceptAnyVerifier {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use rustls::{CertificateError, DigitallySignedStruct, Error, SignatureScheme};

    use super::*;
    use crate::{DriverError, TlsMode};

    #[derive(Debug)]
    struct StubVerifier(fn() -> Error);

    impl ServerCertVerifier for StubVerifier {
        fn verify_server_cert(
            &self,
            _: &CertificateDer<'_>,
            _: &[CertificateDer<'_>],
            _: &ServerName<'_>,
            _: &[u8],
            _: UnixTime,
        ) -> Result<ServerCertVerified, Error> {
            Err((self.0)())
        }

        fn verify_tls12_signature(
            &self,
            _: &[u8],
            _: &CertificateDer<'_>,
            _: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            unreachable!()
        }

        fn verify_tls13_signature(
            &self,
            _: &[u8],
            _: &CertificateDer<'_>,
            _: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            unreachable!()
        }

        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            Vec::new()
        }
    }

    #[test]
    fn disabled_is_none() {
        assert!(
            client_config(TlsMode::Disabled, "db.example.com")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn disabled_ignores_unix_socket_server_name() {
        assert!(
            client_config(TlsMode::Disabled, "/tmp/db.sock")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn verify_full_builds() {
        assert!(
            client_config(TlsMode::VerifyFull, "db.example.com")
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn verify_ca_and_insecure_build() {
        assert!(
            client_config(TlsMode::VerifyCa, "db.example.com")
                .unwrap()
                .is_some()
        );
        assert!(
            client_config(TlsMode::InsecureSkipVerify, "db.example.com")
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn chain_only_tolerates_name_mismatch_only() {
        let cert = CertificateDer::from(vec![0u8]);
        let name = ServerName::try_from("db.example.com").unwrap();
        let now = UnixTime::now();

        let name_err = ChainOnlyVerifier(Arc::new(StubVerifier(|| {
            Error::InvalidCertificate(CertificateError::NotValidForName)
        })));
        assert!(
            name_err
                .verify_server_cert(&cert, &[], &name, &[], now)
                .is_ok()
        );

        let name_ctx_err = ChainOnlyVerifier(Arc::new(StubVerifier(|| {
            Error::InvalidCertificate(CertificateError::NotValidForNameContext {
                expected: ServerName::try_from("other.example.com")
                    .unwrap()
                    .to_owned(),
                presented: Vec::new(),
            })
        })));
        assert!(
            name_ctx_err
                .verify_server_cert(&cert, &[], &name, &[], now)
                .is_ok()
        );

        let issuer_err = ChainOnlyVerifier(Arc::new(StubVerifier(|| {
            Error::InvalidCertificate(CertificateError::UnknownIssuer)
        })));
        assert!(matches!(
            issuer_err.verify_server_cert(&cert, &[], &name, &[], now),
            Err(Error::InvalidCertificate(CertificateError::UnknownIssuer))
        ));
    }

    #[test]
    fn invalid_server_name_is_tls_error() {
        let err = client_config(TlsMode::VerifyFull, "bad name!").unwrap_err();
        assert!(matches!(err, DriverError::Tls(_)), "{err:?}");
    }
}
