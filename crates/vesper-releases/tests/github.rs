//! The GitHub checker against a fake GitHub (synthetic releases, a throwaway signing key).

use protocol::ReleaseChannel;
use vesper_releases::fake::FakeGitHub;
use vesper_releases::github::{self, CheckError, GitHub};
use vesper_releases::sign::{self, PublicKey};

const LINUX: &str = "linux-x86_64";
const WINDOWS: &str = "windows-x86_64";

fn client(fake: &FakeGitHub) -> GitHub {
    GitHub::new(&fake.api(), "example/vesper", "vesper-test").unwrap()
}

fn keys(fake: &FakeGitHub) -> Vec<PublicKey> {
    sign::parse_keys(&[fake.public_key()]).unwrap()
}

/// Two server releases (a stable and a newer beta), an Oriel release and a tag of nothing of
/// ours.
fn site() -> FakeGitHub {
    let fake = FakeGitHub::start();
    fake.release(
        "server-v0.2.0",
        "0.2.0",
        false,
        &[
            (
                "vesper",
                LINUX,
                "vesper_0.2.0-2_amd64.deb",
                b"server 0.2.0 linux",
            ),
            (
                "vesper",
                WINDOWS,
                "vesper-server-0.2.0-setup.exe",
                b"server 0.2.0 win",
            ),
        ],
    );
    fake.release(
        "server-v0.3.0-beta1",
        "0.3.0-beta1",
        true,
        &[(
            "vesper",
            LINUX,
            "vesper_0.3.0-beta1-2_amd64.deb",
            b"server 0.3.0-beta1",
        )],
    );
    fake.release(
        "oriel-v0.2.0",
        "0.2.0",
        false,
        &[(
            "vesper-oriel",
            WINDOWS,
            "vesper-oriel_0.2.0_x64-setup.exe",
            b"oriel 0.2.0",
        )],
    );
    fake.raw_release("nightly", false, false, vec![]);
    fake.raw_release("server-v9.9.9", false, true, vec![]); // a draft
    fake
}

#[test]
fn releases_are_listed_by_line_without_drafts_or_other_tags() {
    let fake = site();
    let gh = client(&fake);
    let rs = gh.releases().unwrap();
    let tags: Vec<&str> = rs.iter().map(|r| r.tag.as_str()).collect();
    assert_eq!(
        tags,
        ["oriel-v0.2.0", "server-v0.3.0-beta1", "server-v0.2.0"]
    );
    assert!(rs[1].prerelease);
    assert_eq!(rs[1].line.prefix, "server");
    assert_eq!(rs[1].version, "0.3.0-beta1");
}

#[test]
fn the_channel_and_the_platform_pick_the_package() {
    let fake = site();
    let gh = client(&fake);
    let rs = gh.releases().unwrap();
    let c = gh
        .latest(&rs, "vesper", LINUX, ReleaseChannel::Stable)
        .unwrap()
        .unwrap();
    assert_eq!(
        (c.tag.as_str(), c.file.name.as_str()),
        ("server-v0.2.0", "vesper_0.2.0-2_amd64.deb")
    );
    let c = gh
        .latest(&rs, "vesper", LINUX, ReleaseChannel::Beta)
        .unwrap()
        .unwrap();
    assert_eq!(c.version, "0.3.0-beta1");
    // The beta has no Windows package: Windows stays on the stable one.
    let c = gh
        .latest(&rs, "vesper", WINDOWS, ReleaseChannel::Beta)
        .unwrap()
        .unwrap();
    assert_eq!(c.file.name, "vesper-server-0.2.0-setup.exe");
    assert!(
        gh.latest(&rs, "vesper-oriel", LINUX, ReleaseChannel::Beta)
            .unwrap()
            .is_none()
    );
    assert!(
        gh.latest(&rs, "vesper-idn-node", LINUX, ReleaseChannel::Beta)
            .unwrap()
            .is_none()
    );
    assert!(gh.find(&rs, "vesper", "0.2.0", WINDOWS).unwrap().is_some());
    assert!(gh.find(&rs, "vesper", "0.1.0", WINDOWS).unwrap().is_none());
    // Each manifest was downloaded once.
    let manifests = fake
        .requests()
        .iter()
        .filter(|r| r.path.ends_with("/manifest.json"))
        .count();
    assert_eq!(manifests, 3);
}

#[test]
fn an_unchanged_list_is_asked_for_with_its_etag() {
    let fake = site();
    let gh = client(&fake);
    gh.releases().unwrap();
    let again = gh.releases().unwrap();
    assert_eq!(again.len(), 3);
    let l = fake.listings();
    assert_eq!(l.len(), 2);
    assert_eq!(l[0].if_none_match, None);
    assert_eq!(l[1].status, 304);
    assert!(l[1].if_none_match.is_some());
    // A new release changes the ETag: the new list comes back.
    fake.release("oriel-v0.3.0", "0.3.0", false, &[]);
    assert_eq!(gh.releases().unwrap().len(), 4);
    assert_eq!(fake.listings()[2].status, 200);
}

#[test]
fn a_rate_limit_is_waited_out_without_asking_again() {
    let fake = site();
    let gh = client(&fake);
    let reset = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 600;
    fake.rate_limit(Some(reset));
    let e = gh.releases().unwrap_err();
    assert_eq!(e, CheckError::RateLimited { until: reset });
    assert!(e.to_string().contains("rate limit"), "{e}");
    // Until the reset, nothing is sent.
    fake.rate_limit(None);
    assert_eq!(
        gh.releases().unwrap_err(),
        CheckError::RateLimited { until: reset }
    );
    assert_eq!(fake.listings().len(), 1);
}

#[test]
fn offline_is_told_apart() {
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let gh = GitHub::new(&format!("http://127.0.0.1:{port}"), "example/vesper", "t").unwrap();
    let e = gh.releases().unwrap_err();
    assert!(matches!(e, CheckError::Offline(_)), "{e:?}");
    assert!(GitHub::new("http://x", "not a repository", "t").is_err());
}

#[test]
fn a_good_package_downloads_and_verifies() {
    let fake = site();
    let gh = client(&fake);
    let dir = tempfile::tempdir().unwrap();
    let rs = gh.releases().unwrap();
    let c = gh
        .latest(&rs, "vesper", WINDOWS, ReleaseChannel::Stable)
        .unwrap()
        .unwrap();
    let d = gh.download(&c, dir.path(), &keys(&fake)).unwrap();
    assert_eq!(std::fs::read(&d.path).unwrap(), b"server 0.2.0 win");
    assert_eq!(d.verified.meta.product, "vesper");
    assert_eq!(d.verified.meta.platform, WINDOWS);
    assert_eq!(d.verified.key_id, fake.signer.public().key_id_hex());
    // Not trusted: the compiled-in keys only.
    let release = sign::parse_keys(sign::RELEASE_KEYS).unwrap();
    let e = gh.download(&c, dir.path(), &release).unwrap_err();
    assert!(
        matches!(&e, CheckError::Refused(m) if m.contains("isn't one of")),
        "{e:?}"
    );
    // A refused download leaves nothing behind but the good one.
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn a_tampered_package_or_a_relabelled_signature_is_refused() {
    let fake = site();
    let gh = client(&fake);
    let dir = tempfile::tempdir().unwrap();
    // The package changed after signing (same size, so only the signature catches it).
    fake.release(
        "oriel-v0.3.0",
        "0.3.0",
        false,
        &[("vesper-oriel", LINUX, "o.deb", b"oriel good")],
    );
    fake.replace_file("oriel-v0.3.0", "o.deb", b"oriel evil".to_vec());
    let rs = gh.releases().unwrap();
    let mut c = gh
        .latest(&rs, "vesper-oriel", LINUX, ReleaseChannel::Stable)
        .unwrap()
        .unwrap();
    c.sha256 = None; // past the manifest's (untrusted) SHA-256: the signature still refuses it
    let e = gh.download(&c, dir.path(), &keys(&fake)).unwrap_err();
    assert!(
        matches!(&e, CheckError::Refused(m) if m.contains("doesn't match")),
        "{e:?}"
    );

    // A package signed for another platform (or version), offered as this one.
    let bytes = b"server 0.4.0 linux";
    fake.raw_release(
        "server-v0.4.0",
        false,
        false,
        vec![
            ("v.deb".into(), bytes.to_vec()),
            (
                "v.deb.minisig".into(),
                fake.sign(bytes, "vesper", "0.4.0", WINDOWS).into_bytes(),
            ),
            (
                "manifest.json".into(),
                br#"{"assets":[{"product":"vesper","platform":"linux-x86_64","file":"v.deb"}]}"#
                    .to_vec(),
            ),
        ],
    );
    let rs = gh.releases().unwrap();
    let c = gh
        .latest(&rs, "vesper", LINUX, ReleaseChannel::Stable)
        .unwrap()
        .unwrap();
    assert_eq!(c.version, "0.4.0");
    let e = gh.download(&c, dir.path(), &keys(&fake)).unwrap_err();
    assert!(
        matches!(&e, CheckError::Refused(m) if m.contains("signed as vesper 0.4.0 for windows")),
        "{e:?}"
    );

    // A signature from someone else's key.
    let stranger = sign::TestSigner::generate();
    let bytes = b"server 0.5.0 linux";
    let comment = "vesper-package product=vesper version=0.5.0 platform=linux-x86_64";
    fake.raw_release(
        "server-v0.5.0",
        false,
        false,
        vec![
            ("v5.deb".into(), bytes.to_vec()),
            (
                "v5.deb.minisig".into(),
                stranger
                    .sign(&sign::Hasher::bytes(bytes), comment)
                    .into_bytes(),
            ),
            (
                "manifest.json".into(),
                br#"{"assets":[{"product":"vesper","platform":"linux-x86_64","file":"v5.deb"}]}"#
                    .to_vec(),
            ),
        ],
    );
    let rs = gh.releases().unwrap();
    let c = gh.find(&rs, "vesper", "0.5.0", LINUX).unwrap().unwrap();
    let e = gh.download(&c, dir.path(), &keys(&fake)).unwrap_err();
    assert!(matches!(&e, CheckError::Refused(_)), "{e:?}");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_missing_signature_or_a_larger_file_is_refused() {
    let fake = site();
    let gh = client(&fake);
    let dir = tempfile::tempdir().unwrap();
    // No .minisig beside the package: nothing to offer.
    fake.raw_release(
        "server-v0.6.0",
        false,
        false,
        vec![
            ("v6.deb".into(), b"x".to_vec()),
            (
                "manifest.json".into(),
                br#"{"assets":[{"product":"vesper","platform":"linux-x86_64","file":"v6.deb"}]}"#
                    .to_vec(),
            ),
        ],
    );
    let rs = gh.releases().unwrap();
    assert!(gh.find(&rs, "vesper", "0.6.0", LINUX).unwrap().is_none());
    // The file grew after GitHub listed its size.
    let c = gh.find(&rs, "vesper", "0.2.0", LINUX).unwrap().unwrap();
    fake.replace_file("server-v0.2.0", "vesper_0.2.0-2_amd64.deb", vec![0; 4096]);
    let e = gh.download(&c, dir.path(), &keys(&fake)).unwrap_err();
    assert!(
        matches!(&e, CheckError::Refused(m) if m.contains("larger")),
        "{e:?}"
    );
}

#[test]
fn the_catalogue_lists_the_products_by_channel_and_platform() {
    let fake = site();
    let gh = client(&fake);
    let rs = gh.releases().unwrap();
    let cat = github::combine(&github::catalogue(&gh, &rs).unwrap());
    let names: Vec<&str> = cat.iter().map(|c| c.product.as_str()).collect();
    assert_eq!(names, ["vesper", "vesper-oriel"]);
    assert_eq!(cat[0].stable.as_deref(), Some("0.2.0"));
    assert_eq!(cat[0].beta.as_deref(), Some("0.3.0-beta1"));
    assert_eq!(cat[0].platforms, [LINUX, WINDOWS]);
    assert_eq!(cat[1].platforms, [WINDOWS]);
}

/// A release without a usable manifest (made by hand, or an unreadable one) offers nothing: the
/// search goes on with older releases, and the catalogue still lists the products (R8 H02-4).
#[test]
fn a_release_without_a_usable_manifest_is_skipped() {
    let fake = site();
    fake.raw_release(
        "server-v0.2.2",
        false,
        false,
        vec![("vesper_0.2.2-1_amd64.deb".into(), b"no manifest".to_vec())],
    );
    fake.raw_release(
        "server-v0.2.1",
        false,
        false,
        vec![("manifest.json".into(), b"{not json".to_vec())],
    );
    let gh = client(&fake);
    let rs = gh.releases().unwrap();
    let c = gh
        .latest(&rs, "vesper", LINUX, ReleaseChannel::Stable)
        .unwrap()
        .unwrap();
    assert_eq!(c.tag, "server-v0.2.0");
    assert!(gh.find(&rs, "vesper", "0.2.2", LINUX).unwrap().is_none());
    let cat = github::combine(&github::catalogue(&gh, &rs).unwrap());
    let names: Vec<&str> = cat.iter().map(|c| c.product.as_str()).collect();
    assert_eq!(names, ["vesper", "vesper-oriel"]);
    assert_eq!(
        cat[0].stable.as_deref(),
        Some("0.2.0"),
        "not the broken 0.2.2"
    );
}

/// More releases than fit one page: the pages after the first are followed, so an old release
/// of a quiet line is still found (R8 H02-5).
#[test]
fn every_page_of_the_release_list_is_read() {
    let fake = site();
    for i in 0..7 {
        let v = format!("0.4.{i}");
        fake.release(
            &format!("oriel-v{v}"),
            &v,
            false,
            &[(
                "vesper-oriel",
                WINDOWS,
                &format!("vesper-oriel_{v}_x64-setup.exe"),
                v.as_bytes(),
            )],
        );
    }
    fake.page_size(3);
    let gh = client(&fake);
    let rs = gh.releases().unwrap();
    assert_eq!(rs.len(), 10, "{rs:?}");
    let c = gh
        .latest(&rs, "vesper", WINDOWS, ReleaseChannel::Stable)
        .unwrap()
        .unwrap();
    assert_eq!(c.tag, "server-v0.2.0");
    assert!(fake.listings().iter().any(|r| r.path.contains("page=4")));
    // Unchanged: the first page's ETag answers for the whole list.
    let before = fake.listings().len();
    assert_eq!(gh.releases().unwrap().len(), 10);
    assert_eq!(fake.listings().len(), before + 1);
    assert_eq!(fake.listings().last().unwrap().status, 304);
}

/// A cancelled client (the program is stopping) asks nothing more and downloads nothing, and
/// leaves no partial file (R8 R1-2).
#[test]
fn a_cancelled_client_stops() {
    let fake = site();
    let gh = client(&fake);
    let dir = tempfile::tempdir().unwrap();
    let rs = gh.releases().unwrap();
    let c = gh
        .latest(&rs, "vesper", WINDOWS, ReleaseChannel::Stable)
        .unwrap()
        .unwrap();
    let asked = fake.requests().len();
    gh.cancel();
    let e = gh.download(&c, dir.path(), &keys(&fake)).unwrap_err();
    assert!(
        matches!(&e, CheckError::Other(m) if m == "stopped"),
        "{e:?}"
    );
    assert!(gh.releases().is_err());
    assert_eq!(fake.requests().len(), asked);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

/// Each platform's entry has that platform's versions: a stable release without a Windows
/// package isn't offered for Windows, nor a beta's platforms with the stable's version
/// (R8 X1-1).
#[test]
fn the_catalogue_offers_each_platform_its_own_versions() {
    let fake = site();
    fake.release(
        "server-v0.2.5",
        "0.2.5",
        false,
        &[(
            "vesper",
            LINUX,
            "vesper_0.2.5-1_amd64.deb",
            b"server 0.2.5 linux",
        )],
    );
    fake.release(
        "oriel-v0.3.0-beta1",
        "0.3.0-beta1",
        true,
        &[(
            "vesper-oriel",
            LINUX,
            "vesper-oriel_0.3.0-beta1_amd64.deb",
            b"oriel beta",
        )],
    );
    let gh = client(&fake);
    let rs = gh.releases().unwrap();
    let cat = github::catalogue(&gh, &rs).unwrap();
    let entry = |product: &str, platform: &str| {
        cat.iter()
            .find(|c| c.product == product && c.platforms == [platform])
            .unwrap_or_else(|| panic!("{product} {platform}: {cat:?}"))
            .clone()
    };
    let l = entry("vesper", LINUX);
    assert_eq!(
        (l.stable.as_deref(), l.beta.as_deref()),
        (Some("0.2.5"), Some("0.3.0-beta1"))
    );
    let w = entry("vesper", WINDOWS);
    assert_eq!(
        (w.stable.as_deref(), w.beta.as_deref()),
        (Some("0.2.0"), None)
    );
    // Oriel: stable on Windows only, the beta on Linux only.
    let ow = entry("vesper-oriel", WINDOWS);
    assert_eq!(
        (ow.stable.as_deref(), ow.beta.as_deref()),
        (Some("0.2.0"), None)
    );
    let ol = entry("vesper-oriel", LINUX);
    assert_eq!(
        (ol.stable.as_deref(), ol.beta.as_deref()),
        (None, Some("0.3.0-beta1"))
    );
}

/// A download that stops (the connection dropped) keeps what arrived and carries on from there
/// with a `Range` request; a stop asked for by the caller keeps it too; a refused package is
/// removed.
#[test]
fn a_download_that_stops_carries_on_from_where_it_stopped() {
    let fake = site();
    let gh = client(&fake);
    let dir = tempfile::tempdir().unwrap();
    let bytes: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    fake.release(
        "oriel-v0.4.0",
        "0.4.0",
        false,
        &[("vesper-oriel", LINUX, "o.deb", &bytes)],
    );
    let rs = gh.releases().unwrap();
    let c = gh
        .latest(&rs, "vesper-oriel", LINUX, ReleaseChannel::Stable)
        .unwrap()
        .unwrap();
    let part = dir.path().join("o.deb.part");
    fake.cut_after("oriel-v0.4.0", "o.deb", 124_000);
    let mut seen = Vec::new();
    let e = gh
        .download_resumable(&c, &part, &keys(&fake), &mut |n, t| {
            seen.push((n, t));
            true
        })
        .unwrap_err();
    assert!(matches!(e, CheckError::Offline(_)), "{e:?}");
    assert_eq!(std::fs::metadata(&part).unwrap().len(), 124_000);
    assert_eq!(seen.last(), Some(&(124_000, Some(200_000))));
    // The caller stops it: kept as it is.
    let e = gh
        .download_resumable(&c, &part, &keys(&fake), &mut |_, _| false)
        .unwrap_err();
    assert_eq!(e, CheckError::Other("stopped".into()));
    assert_eq!(std::fs::metadata(&part).unwrap().len(), 124_000);
    // Carried on: only the rest is asked for, and the whole verifies.
    let mut first = None;
    let d = gh
        .download_resumable(&c, &part, &keys(&fake), &mut |n, t| {
            first.get_or_insert((n, t));
            true
        })
        .unwrap();
    assert_eq!(first, Some((124_000, Some(200_000))));
    assert_eq!(std::fs::read(&d.path).unwrap(), bytes);
    assert_eq!(d.verified.meta.version, "0.4.0");
    // A part that isn't the file's start is refused at the end, and removed.
    std::fs::write(&part, vec![7u8; 1000]).unwrap();
    let e = gh
        .download_resumable(&c, &part, &keys(&fake), &mut |_, _| true)
        .unwrap_err();
    assert!(matches!(e, CheckError::Refused(_)), "{e:?}");
    assert!(!part.exists());
}
