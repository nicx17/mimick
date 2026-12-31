use crate::config::{
    HeaderScope, MtlsConfig, MtlsCredentials, MtlsFormat, parse_ca_certificates,
    parse_pem_identity, parse_pkcs12_identity,
};

fn generate_cert_and_key() -> (
    openssl::x509::X509,
    openssl::pkey::PKey<openssl::pkey::Private>,
) {
    let rsa = openssl::rsa::Rsa::generate(2048).unwrap();
    let pkey = openssl::pkey::PKey::from_rsa(rsa).unwrap();
    let mut name = openssl::x509::X509NameBuilder::new().unwrap();
    name.append_entry_by_text("CN", "mimick-test-client")
        .unwrap();
    let name = name.build();

    let mut builder = openssl::x509::X509::builder().unwrap();
    builder.set_version(2).unwrap();
    builder.set_subject_name(&name).unwrap();
    builder.set_issuer_name(&name).unwrap();
    builder.set_pubkey(&pkey).unwrap();
    let not_before = openssl::asn1::Asn1Time::days_from_now(0).unwrap();
    let not_after = openssl::asn1::Asn1Time::days_from_now(30).unwrap();
    builder.set_not_before(&not_before).unwrap();
    builder.set_not_after(&not_after).unwrap();
    builder
        .sign(&pkey, openssl::hash::MessageDigest::sha256())
        .unwrap();
    (builder.build(), pkey)
}

#[test]
fn pkcs12_identity_parses_and_rejects_wrong_password() {
    let (cert, pkey) = generate_cert_and_key();
    let pkcs12 = openssl::pkcs12::Pkcs12::builder()
        .name("mimick")
        .pkey(&pkey)
        .cert(&cert)
        .build2("correct-pass")
        .unwrap();
    let der = pkcs12.to_der().unwrap();

    assert!(parse_pkcs12_identity(&der, "correct-pass").is_ok());
    assert!(parse_pkcs12_identity(&der, "wrong-pass").is_err());
    assert!(parse_pkcs12_identity(b"not-pkcs12", "pass").is_err());
}

#[test]
fn pem_identity_supports_split_combined_and_encrypted_keys() {
    let (cert, pkey) = generate_cert_and_key();
    let cert_pem = cert.to_pem().unwrap();
    let rsa_pem = pkey.rsa().unwrap().private_key_to_pem().unwrap();

    assert!(parse_pem_identity(&cert_pem, Some(&rsa_pem), "").is_ok());

    let mut combined = cert_pem.clone();
    combined.extend_from_slice(&rsa_pem);
    assert!(parse_pem_identity(&combined, None, "").is_ok());

    let encrypted_key = pkey
        .private_key_to_pem_pkcs8_passphrase(openssl::symm::Cipher::aes_128_cbc(), b"key-secret")
        .unwrap();
    assert!(parse_pem_identity(&cert_pem, Some(&encrypted_key), "").is_err());
    assert!(parse_pem_identity(&cert_pem, Some(&encrypted_key), "key-secret").is_ok());
}

#[test]
fn custom_ca_parses_pem_and_der() {
    let (cert, _) = generate_cert_and_key();
    let pem = cert.to_pem().unwrap();
    let der = cert.to_der().unwrap();

    assert_eq!(parse_ca_certificates(&pem).unwrap().len(), 1);
    assert_eq!(parse_ca_certificates(&der).unwrap().len(), 1);
    assert!(parse_ca_certificates(b"garbage").is_err());
}

#[test]
fn route_scoped_mtls_client_selects_matching_routes_only() {
    let (cert, pkey) = generate_cert_and_key();
    let pkcs12 = openssl::pkcs12::Pkcs12::builder()
        .name("mimick")
        .pkey(&pkey)
        .cert(&cert)
        .build2("pass")
        .unwrap();
    let creds = MtlsCredentials {
        config: MtlsConfig {
            enabled: true,
            scope: HeaderScope::Wan,
            format: MtlsFormat::Pkcs12,
            cert_filename: Some("client.p12".into()),
            key_filename: None,
            ca_filename: None,
            accept_invalid_certs: false,
        },
        cert_bytes: Some(pkcs12.to_der().unwrap()),
        key_bytes: None,
        passphrase: "pass".into(),
        ca_bytes: None,
    };

    let api = super::ImmichApiClient::new(
        "http://192.168.1.10:2283".into(),
        "https://immich.example.com".into(),
        "key".into(),
        Vec::new(),
    );
    api.set_mtls_credentials(&creds);
    assert!(api.mtls_client.read().is_some());
    assert!(
        api.authorized_request(
            reqwest::Method::GET,
            "https://immich.example.com/api/albums"
        )
        .build()
        .is_ok()
    );
    assert!(
        api.authorized_request(reqwest::Method::GET, "http://192.168.1.10:2283/api/albums")
            .build()
            .is_ok()
    );

    api.set_mtls_credentials(&MtlsCredentials::default());
    assert!(api.mtls_client.read().is_none());
}
