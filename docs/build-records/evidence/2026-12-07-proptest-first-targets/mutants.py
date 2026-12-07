#!/usr/bin/env python3
# One planted defect per property, each run against exactly that property
# (`cargo test --lib -- --exact <path>`); every file restored afterwards.
import json, os, re, subprocess, sys

WT = "/home/hermes/wt/rikurinode-proptest"
SRC = f"{WT}/control-plane/crates/rikuri-control/src"
OUT = os.environ.get("OUT", "/home/hermes/.hermes/cache/scratch/proptest-mutants.jsonl")

M = [
 # hostname
 ("H1", "hostname::properties::any_bytes_are_judged_without_a_panic", "hostname.rs",
  "the not-little-endian refusal is `BusError::Denied`, not `Protocol`",
  [('return Err(BusError::Protocol("a message that is not little-endian"));',
    'return Err(BusError::Denied("a message that is not little-endian".into()));')]),
 ("H2", "hostname::properties::any_plausible_header_is_judged_without_a_panic", "hostname.rs",
  "a size over the limit panics (`.expect`) instead of being refused",
  [('        .filter(|&total| total <= MAX_MESSAGE)\n        .ok_or(BusError::Protocol("a message over the size limit"))?;',
    '        .filter(|&total| total <= MAX_MESSAGE)\n        .expect("planted: a size assumed to fit");')]),
 ("H3", "hostname::properties::any_header_fields_are_judged_without_a_panic", "hostname.rs",
  "a string field sliced unchecked (`&buf[pos..end]`)",
  [("let bytes = buf.get(pos..end).ok_or(SHORT)?;", "let bytes = &buf[pos..end];")]),
 ("H4", "hostname::properties::a_string_field_without_its_nul_is_refused", "hostname.rs",
  "a string field's trailing-NUL check removed",
  [("if buf.get(end) != Some(&0) {\n                    return Err(SHORT);\n                }\n", "")]),
 ("H5", "hostname::properties::a_message_over_the_limit_is_refused_at_once", "hostname.rs",
  "the `total <= MAX_MESSAGE` filter dropped",
  [("        .filter(|&total| total <= MAX_MESSAGE)\n", "")]),
 ("H6", "hostname::properties::the_calls_this_client_writes_read_back", "hostname.rs",
  "the serial read with its low bit set",
  [("let serial = u32_at(buf, 8)?;", "let serial = u32_at(buf, 8)? | 1;")]),
 ("H7", "hostname::properties::a_name_is_accepted_exactly_by_its_rule", "hostname.rs",
  "`NodeName::parse` admits `localhost`",
  [('if label_ok && lower != "localhost" {', "if label_ok {")]),
 ("H8", "hostname::properties::a_name_round_trips_through_a_hostname_file", "hostname.rs",
  "the name line trimmed at its end only",
  [(".map(str::trim)\n        .find(", ".map(str::trim_end)\n        .find(")]),
 # names
 ("N1", "names::properties::any_list_and_header_are_judged_without_a_panic", "names.rs",
  "a header capped at 40 bytes by byte index (panics inside a character)",
  [("let raw = raw.trim();", "let raw = raw[..raw.len().min(40)].trim();")]),
 ("N2", "names::properties::an_admitted_origin_is_https_and_an_admitted_host", "names.rs",
  "`origin_allowed` judges only the part before a path",
  [("!host.is_empty() && !host.contains('/') && self.host_allowed(host)",
    "self.host_allowed(host.split('/').next().unwrap_or(\"\"))")]),
 ("N3", "names::properties::an_allowed_name_with_more_after_it_is_refused", "names.rs",
  "`host_allowed` by prefix match",
  [("Some(Host::Name(name)) => self.names.contains(&name),",
    "Some(Host::Name(name)) => self.names.iter().any(|n| name.starts_with(n.as_str())),")]),
 ("N4", "names::properties::an_allowed_name_with_any_port_is_admitted", "names.rs",
  "a port of five digits refused",
  [("port.len() <= 5", "port.len() <= 4")]),
 # claim
 ("C1", "claim::properties::normalize_strips_dashes_and_spaces_and_is_idempotent", "claim.rs",
  "`normalize` lower-cases",
  [(".flat_map(char::to_uppercase)", ".flat_map(char::to_lowercase)")]),
 ("C2", "claim::properties::dashes_and_spaces_anywhere_do_not_change_a_code", "claim.rs",
  "`normalize` keeps spaces",
  [("matches!(c, '-' | ' ')", "matches!(c, '-')")]),
 ("C3", "claim::properties::any_other_input_against_an_armed_claim_is_refused_and_counted", "claim.rs",
  "`attempt` checks the typed code without normalizing",
  [("password::verify(&normalize(input), &file.hash)", "password::verify(input, &file.hash)")]),
 # session
 ("S1", "session::properties::any_cookie_header_is_read_without_a_panic", "session.rs",
  "an empty session cookie value returned",
  [("        .filter(|value| !value.is_empty())\n", "")]),
 ("S2", "session::properties::the_session_cookie_is_found_among_others", "session.rs",
  "only the first cookie of the header read",
  [(".split(';')\n        .map(str::trim)", ".split(';')\n        .take(1)\n        .map(str::trim)")]),
 ("S3", "session::properties::a_longer_cookie_name_is_not_the_session", "session.rs",
  "a cookie name matched by `starts_with`",
  [("pair.strip_prefix(COOKIE)\n                .and_then(|rest| rest.strip_prefix('='))",
    "pair.split_once('=').filter(|(k, _)| k.starts_with(COOKIE)).map(|(_, v)| v)")]),
 ("S4", "session::properties::a_record_is_admitted_exactly_by_its_rule", "session.rs",
  "`verify_record` ignores the issuer",
  [("record.issuer == issuer\n        && ", "")]),
 ("S5", "session::properties::a_record_near_its_edges", "session.rs",
  "`verify_record` with an inclusive expiry",
  [("now_unix < record.expires_unix", "now_unix <= record.expires_unix")]),
 # stepup
 ("U1", "stepup::properties::normalize_is_idempotent_and_canonical", "stepup.rs",
  "the method not trimmed",
  [("method: method.trim().to_ascii_uppercase(),", "method: method.to_ascii_uppercase(),")]),
 ("U2", "stepup::properties::a_query_or_trailing_slashes_keep_the_action", "stepup.rs",
  "one trailing slash stripped only",
  [("let trimmed = path.trim_end_matches('/');", "let trimmed = path.strip_suffix('/').unwrap_or(path);")]),
 ("U3", "stepup::properties::different_paths_are_different_actions", "stepup.rs",
  "the path cut to its first two bytes",
  [("path: path.to_ascii_lowercase(),", "path: path[..path.len().min(2)].to_ascii_lowercase(),")]),
 # password
 ("P1", "password::properties::a_password_is_admitted_exactly_by_its_rule", "password.rs",
  "exactly 1024 bytes refused",
  [("if bytes > MAX_BYTES {", "if bytes >= MAX_BYTES {")]),
 # restart
 ("R1", "restart::properties::any_bytes_are_refused_without_a_panic", "restart.rs",
  "an unreadable entry's message loses its prefix",
  [("format!(\"not this boot's entry: {e}\")", "format!(\"unreadable: {e}\")")]),
 ("R2", "restart::properties::an_entry_reads_back_as_written", "restart.rs",
  "a first boot with a last-alive time admitted",
  [("RestartCause::FirstBoot => entry.last_alive.is_none(),", "RestartCause::FirstBoot => true,")]),
 ("R3", "restart::properties::a_boot_id_of_another_form_is_refused", "restart.rs",
  "the boot id admits `g`",
  [("b'0'..=b'9' | b'a'..=b'f'", "b'0'..=b'9' | b'a'..=b'g'")]),
 # listen
 ("L1", "listen::properties::any_text_is_judged_without_a_panic", "listen.rs",
  "the text kept trimmed in the error",
  [("spec: spec.to_owned(),", "spec: spec.trim().to_owned(),")]),
 ("L2", "listen::properties::every_address_reads_back", "listen.rs",
  "only IPv4 addresses read",
  [("spec.parse().map_err(", "spec.parse::<std::net::SocketAddrV4>().map(SocketAddr::V4).map_err(")]),
 # http
 ("J1", "http::properties::any_bytes_are_read_or_refused_without_a_panic", "http.rs",
  "the name field's reading slices its first byte (panics on an empty or non-ASCII name)",
  [("struct RenameRequest {\n    name: String,\n}\n",
    "struct RenameRequest {\n    #[serde(deserialize_with = \"planted_first\")]\n    name: String,\n}\n"
    "fn planted_first<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {\n"
    "    let s = String::deserialize(d)?;\n    let _first = &s[..1];\n    Ok(s)\n}\n")]),
 ("J2", "http::properties::a_well_formed_body_reads_back", "http.rs",
  "the step-up path read from the method field",
  [("    method: String,\n    path: String,\n}",
    "    method: String,\n    #[serde(rename = \"method\")]\n    path: String,\n}")]),
 ("J3", "http::properties::a_body_missing_its_password_is_refused", "http.rs",
  "`PasswordChange.password` defaulted when missing",
  [("struct PasswordChange {\n    password:", "struct PasswordChange {\n    #[serde(default)]\n    password:")]),
 # prop
 ("Q1", "prop::tests::the_configuration_is_seeded_and_writes_nothing", "prop.rs",
  "failure persistence left at proptest's default",
  [("        failure_persistence: None,\n", "")]),
 ("Q2", "prop::tests::two_runs_draw_the_same_inputs", "prop.rs",
  "the configuration unseeded (`RngSeed::Random`)",
  [("rng_seed: RngSeed::Fixed(SEED),", "rng_seed: RngSeed::Random,")]),
]

only = set(sys.argv[1:])
env = dict(os.environ, SAFE_RUN_ALLOW_NO_NAMESPACE="1")
for mid, test, fname, label, edits in M:
    if only and mid not in only:
        continue
    path = f"{SRC}/{fname}"
    orig = open(path).read()
    text = orig
    missing = [o for o, _ in edits if o not in text]
    if missing:
        rec = dict(id=mid, test=test, label=label, result="PATTERN MISSING")
    else:
        for o, n in edits:
            text = text.replace(o, n, 1)
        try:
            open(path, "w").write(text)
            p = subprocess.run(
                ["scripts/quality/safe-run.sh", "scripts/cargo.sh", "test", "--locked", "--offline",
                 "--manifest-path", "control-plane/Cargo.toml", "-p", "rikuri-control", "--lib",
                 "--", "--exact", test],
                cwd=WT, env=env, capture_output=True, text=True)
        finally:
            open(path, "w").write(orig)
        out = p.stdout + p.stderr
        summary = re.search(r"test result: \w+\. (\d+) passed; (\d+) failed", out)
        if not summary:
            result = "NO TEST RESULT (compile error?)"
        elif summary.groups() == ("0", "1"):
            result = "CAUGHT"
        elif summary.groups() == ("1", "0"):
            result = "SURVIVED"
        else:
            result = f"ODD {summary.group(0)}"
        why = [l.strip() for l in out.splitlines()
               if re.search(r"Test failed|minimal failing input|panicked at|assertion|error\[", l)][:3]
        rec = dict(id=mid, test=test, label=label, result=result, rc=p.returncode,
                   summary=summary.group(0) if summary else None, why=why)
    rec["restored"] = open(path).read() == orig
    print(json.dumps(rec), flush=True)
    with open(OUT, "a") as f:
        f.write(json.dumps(rec) + "\n")
