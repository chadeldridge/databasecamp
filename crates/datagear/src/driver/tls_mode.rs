/// How the server certificate is verified. Weakening this is always explicit.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum TlsMode {
    /// Verify the certificate chain and host name.
    #[default]
    VerifyFull,
    /// Verify the certificate chain only.
    VerifyCa,
    /// Encrypt but do not verify the server.
    InsecureSkipVerify,
    /// No TLS.
    Disabled,
}
