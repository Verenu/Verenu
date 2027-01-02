pub fn validate_release_config(
    required: bool,
    token: Option<&str>,
    host: Option<&str>,
) -> Result<(), &'static str> {
    if !required {
        return Ok(());
    }

    let token = token.unwrap_or_default();
    if token.trim().is_empty() || token.trim() != token || token.chars().any(char::is_whitespace) {
        return Err("release build requires a non-empty POSTHOG_PROJECT_TOKEN");
    }

    let host = host.unwrap_or_default();
    if !host.starts_with("https://") || host.chars().any(char::is_whitespace) {
        return Err("release build requires POSTHOG_HOST to be an HTTPS URL");
    }
    let Ok(parsed_host) = url::Url::parse(host) else {
        return Err("release build requires POSTHOG_HOST to be an HTTPS URL");
    };
    if parsed_host.scheme() != "https"
        || parsed_host.host_str().is_none()
        || !parsed_host.username().is_empty()
        || parsed_host.password().is_some()
        || parsed_host.path() != "/"
        || parsed_host.query().is_some()
        || parsed_host.fragment().is_some()
    {
        return Err("release build requires POSTHOG_HOST to be an HTTPS URL");
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate_release_config;

    #[test]
    fn only_release_builds_need_a_token_and_a_plain_https_host() {
        const HOST: Option<&str> = Some("https://us.i.posthog.com");
        const NO_TOKEN: Result<(), &str> = Err("release build requires a non-empty POSTHOG_PROJECT_TOKEN");
        const BAD_HOST: Result<(), &str> = Err("release build requires POSTHOG_HOST to be an HTTPS URL");
        let token = Some("test-ingestion-token");
        for (required, token, host, expected) in [
            (false, None, None, Ok(())),
            (true, Some("  "), HOST, NO_TOKEN),
            (true, token, HOST, Ok(())),
            (true, token, Some("https://us.i.posthog.com/"), Ok(())),
            (true, token, None, BAD_HOST),
            (true, token, Some("http://us.i.posthog.com"), BAD_HOST),
            (true, token, Some("https:// "), BAD_HOST),
            (true, token, Some("https://us.i.posthog.com/path"), BAD_HOST),
            (true, token, Some("https://user@us.i.posthog.com"), BAD_HOST),
            (true, token, Some("https://us.i.posthog.com:bad"), BAD_HOST),
            (true, token, Some("https://us.i.posthog.com:99999"), BAD_HOST),
        ] {
            assert_eq!(validate_release_config(required, token, host), expected, "{token:?} {host:?}");
        }
    }
}
