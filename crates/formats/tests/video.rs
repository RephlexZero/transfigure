//! Video is only in the build that is tried on real devices.

use formats::*;

#[cfg(feature = "video")]
const FILMS: [&str; 6] = ["mp4", "mov", "webm", "mkv", "ts", "gif"];
const TARGETS: [&str; 4] = ["mp4", "mov", "webm", "mkv"];

fn all() -> Engines {
    Engine::ALL.into_iter().collect()
}

#[cfg(not(feature = "video"))]
#[test]
fn no_video_is_on_offer_even_with_an_engine_for_it() {
    for f in FORMATS {
        for to in outputs(f.id, &all()) {
            assert!(!TARGETS.contains(&to), "{} to {to}", f.id);
        }
    }
    for from in ["mp4", "mov"] {
        assert_eq!(first(from, &all()), Some("mp3"));
        assert!(!outputs(from, &all()).contains(&"gif"));
    }
    assert!(["webm", "mkv", "ts"].iter().all(|id| format(id).is_none()));
    let webm = sniff(b"\x1a\x45\xdf\xa3....B\x82\x84webm", b"", "a.webm");
    assert_eq!((webm.id, webm.refuse), (None, Some("a WebM video")));
}

#[cfg(feature = "video")]
mod with_video {
    use super::*;

    fn packets(from: usize, size: usize) -> Vec<u8> {
        let mut bytes = vec![0; 4000];
        let starts = (from..bytes.len()).step_by(size);
        starts.for_each(|at| bytes[at] = 0x47);
        bytes
    }

    fn steps(from: &str, to: &str) -> Vec<String> {
        let from = format(from).unwrap().id;
        let route = route(&[from], to, &Job::default(), &all()).unwrap();
        let one = |h: &Hop| format!("{}: {}→{}", h.engine.name(), h.from, h.to);
        route.each[0].iter().map(one).collect()
    }

    #[test]
    fn every_video_becomes_every_other_and_sound() {
        for from in FILMS {
            let to = outputs(format(from).unwrap().id, &all());
            for wanted in TARGETS {
                if from == "gif" && matches!(wanted, "mov" | "mkv") {
                    continue;
                }
                assert!(to.contains(&wanted), "{from} to {wanted}");
            }
            assert_eq!(to.contains(&"mp3"), from != "gif", "{from}");
            assert!(from == "gif" || !to.contains(&"jpg"));
        }
        assert_eq!(first("mp4", &all()), Some("mp3"));
        assert_eq!(first("ts", &all()), Some("mp4"));
        assert_eq!(first("gif", &all()), Some("png"));
    }

    #[test]
    fn sound_from_an_mp4_is_carried_over_by_the_engine_that_can() {
        assert_eq!(steps("mp4", "m4a"), ["audio-more: mp4→m4a"]);
        assert_eq!(steps("mov", "mp3"), ["audio: mov→mp3"]);
        assert_eq!(steps("webm", "mp3"), ["media: webm→pcm", "audio: pcm→mp3"]);
        assert_eq!(steps("mkv", "gif"), ["media: mkv→gif"]);
    }

    #[test]
    fn what_this_browser_cannot_write_is_not_offered() {
        let less = |without| Engine::ALL.into_iter().filter(|e| *e != without).collect();
        let no_webm = outputs("mov", &less(Engine::Webm));
        assert!(!no_webm.contains(&"webm") && no_webm.contains(&"mp4"));
        assert_eq!(first("mov", &less(Engine::Media)), Some("mp3"));
        assert_eq!(first("webm", &less(Engine::Media)), None);
    }

    #[test]
    fn broadcasts_are_told_from_programs_in_typescript() {
        let seen = |bytes: &[u8], name| sniff(bytes, b"", name);
        for (from, size) in [(0, 188), (4, 192)] {
            assert_eq!(seen(&packets(from, size), "a.mts").id, Some("ts"));
            assert_eq!(seen(&packets(from, size), "a.mpg").id, Some("ts"));
        }
        let code = seen(b"export const a: number = 1;", "a.ts");
        assert_eq!(code, Sniffed::default());
        assert_eq!(seen(b"GIF89a", "a.ts").id, Some("gif"));
        assert_eq!(seen(b"\x1a\x45\xdf\xa3..webm", "a").id, Some("webm"));
        assert_eq!(seen(b"\x1a\x45\xdf\xa3..matroska", "a").id, Some("mkv"));
        assert_eq!(seen(b"RIFF....AVI LIST", "a").refuse, Some("an AVI video"));
        assert_eq!(seen(b"\0\0\x01\xba", "a.mpg").refuse, Some("an MPEG video"));
    }
}
