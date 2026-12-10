use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;

use super::*;

fn output(code: i32, stdout: &str, stderr: &str) -> Output {
    Output {
        status: ExitStatus::from_raw(code << 8),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.as_bytes().to_vec(),
    }
}

#[test]
fn the_domain_is_the_machines_own_name_among_those_tailscale_issues_certificates_for() {
    let status = r#"{"BackendState":"Running","Self":{"DNSName":"kawa.tail085fe0.ts.net."},
        "CertDomains":["other.tail085fe0.ts.net","kawa.tail085fe0.ts.net"]}"#;

    assert_eq!(
        domain_of(&output(0, status, "")),
        Ok("kawa.tail085fe0.ts.net".into())
    );
}

#[test]
fn a_tailnet_without_https_names_no_certificate_domain() {
    let without = r#"{"BackendState":"Running","Self":{"DNSName":"kawa.tail085fe0.ts.net."}}"#;
    let empty = r#"{"BackendState":"Running","CertDomains":null}"#;

    assert_eq!(
        domain_of(&output(0, without, "")),
        Err(HttpsUnavailable::NotEnabled)
    );
    assert_eq!(
        domain_of(&output(0, empty, "")),
        Err(HttpsUnavailable::NotEnabled)
    );
}

#[test]
fn a_failed_status_gives_tailscales_first_line_of_error() {
    let failed = output(1, "", "\nfailed to connect to local tailscaled\nmore\n");

    assert_eq!(
        domain_of(&failed),
        Err(HttpsUnavailable::Failed(
            "failed to connect to local tailscaled".into()
        ))
    );
}

#[test]
fn a_user_who_is_not_tailscales_operator_is_told_how_to_become_it() {
    let denied = output(
        1,
        "",
        "Access denied: cert access denied\n\nUse 'sudo tailscale cert ...'.\n",
    );

    let refusal = certificate_of(denied).unwrap_err();

    assert_eq!(refusal, HttpsUnavailable::Denied);
    assert!(
        refusal
            .to_string()
            .contains("sudo tailscale set --operator=$USER"),
        "{refusal}"
    );
}

#[test]
fn a_certificate_is_what_tailscale_wrote_on_its_output() {
    let pem = "-----BEGIN CERTIFICATE-----\nMII\n-----END CERTIFICATE-----\n";

    assert_eq!(
        certificate_of(output(0, pem, "")),
        Ok(pem.as_bytes().to_vec())
    );
    assert_eq!(
        certificate_of(output(1, "", "acme: rate limited\n")),
        Err(HttpsUnavailable::Failed("acme: rate limited".into()))
    );
}
