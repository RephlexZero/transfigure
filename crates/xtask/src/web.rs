//! What is asked of the site as it is served: the files of the build that is
//! live, before a deploy, and whether the pages arrive as built, after it.

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::{Outcome, site};

struct Answer {
    status: u16,
    /// Names in lower case.
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Answer {
    fn header(&self, name: &str) -> Option<&str> {
        let mut all = self.headers.iter();
        all.find(|(n, _)| n == name)
            .map(|(_, value)| value.as_str())
    }
}

/// Asks the way a browser does, because the host changes pages only for those.
fn get(url: &str) -> Outcome<Answer> {
    let output = Command::new("curl")
        .args([
            "--silent",
            "--show-error",
            "--compressed",
            "--max-time",
            "60",
        ])
        .args(["--retry", "3", "--dump-header", "/dev/stderr"])
        .args([
            "--user-agent",
            "Mozilla/5.0 (X11; Linux x86_64) Chrome/140.0",
        ])
        .args(["--header", "Accept: text/html,*/*"])
        .arg(url)
        .output()?;
    if !output.status.success() {
        return Err(format!("{url}: {}", String::from_utf8_lossy(&output.stderr)).into());
    }
    let heads = String::from_utf8_lossy(&output.stderr).replace('\r', "");
    let last = heads.trim_end().rsplit("\n\n").next().unwrap_or_default();
    let status = last.split(' ').nth(1).and_then(|s| s.parse().ok());
    Ok(Answer {
        status: status.ok_or("no status")?,
        headers: last
            .lines()
            .filter_map(|l| l.split_once(':'))
            .map(|(name, value)| (name.to_lowercase(), value.trim().to_string()))
            .collect(),
        body: output.stdout,
    })
}

/// Brings along the files of the build that is live now, for tabs that are
/// still open on it: a deploy leaves nothing else of the one before.
pub fn carry(live: &str, dist: &Path) -> Outcome {
    let live = live.trim_end_matches('/');
    let sw = String::from_utf8(get(&format!("{live}/sw.js"))?.body)?;
    let mut brought = 0;
    for url in sw.split('"').filter(|s| s.starts_with("/a/")) {
        let name = url.strip_prefix("/a/").unwrap_or_default();
        let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        if !name.chars().all(safe) {
            return Err(format!("the live site lists {url}").into());
        }
        let place = dist.join("a").join(name);
        if place.exists() {
            continue;
        }
        let answer = get(&format!("{live}{url}"))?;
        let sum = site::hash(&answer.body);
        if answer.status != 200 || !name.contains(&format!("-{sum}.")) {
            return Err(format!("{url} is not what its name says").into());
        }
        fs::write(place, answer.body)?;
        brought += 1;
    }
    println!("{brought} files of the live build came along");
    Ok(())
}

/// Every script of a page, by its address or its text.
fn scripts(html: &str) -> Vec<&str> {
    let all = html.split("<script").skip(1);
    all.filter_map(|s| s.split("</script>").next()).collect()
}

fn page_faults(page: &str, answer: &Answer, built: &str) -> Vec<String> {
    let mut faults = Vec::new();
    let html = String::from_utf8_lossy(&answer.body);
    let ours = scripts(built);
    for script in scripts(&html) {
        if !ours.contains(&script) {
            let start: String = script.chars().take(90).collect();
            faults.push(format!(
                "{page} has a script that isn't ours: <script{start}"
            ));
        }
    }
    if html != built && faults.is_empty() {
        faults.push(format!("{page} is not the page that was built"));
    }
    for name in ["set-cookie", "nel", "report-to"] {
        if answer.header(name).is_some() {
            faults.push(format!("{page} comes with a {name} header"));
        }
    }
    faults
}

/// Checks what only shows once the site is served.
pub fn live(at: &str, preview: &str, dist: &Path) -> Outcome {
    let at = at.trim_end_matches('/');
    let mut faults = Vec::new();
    for (file, built) in site::pages_of(dist)? {
        let path = file.trim_end_matches(".html");
        let path = if path == "index" { "" } else { path };
        let answer = get(&format!("{at}/{path}"))?;
        let coding = answer.header("content-encoding").unwrap_or("nothing");
        println!("/{path}: {} bytes, packed with {coding}", built.len());
        faults.extend(page_faults(&format!("/{path}"), &answer, &built));
        let expected = if path == "404" {
            [200, 404]
        } else {
            [200, 200]
        };
        if !expected.contains(&answer.status) {
            faults.push(format!("/{path} answers {}", answer.status));
        }
        if let Some(robots) = answer.header("x-robots-tag") {
            faults.push(format!("/{path} says {robots} to search engines"));
        }
    }
    let lost = get(&format!("{at}/nothing-is-here"))?;
    if lost.status != 404 {
        faults.push("an address with nothing at it doesn't answer 404".into());
    }
    let built = fs::read_to_string(dist.join("404.html"))?;
    faults.extend(page_faults("/nothing-is-here", &lost, &built));
    let robots = get(&format!("{}/", preview.trim_end_matches('/')))?;
    if robots.header("x-robots-tag") != Some("noindex") {
        faults.push(format!("{preview} may be listed by search engines"));
    }
    match faults.len() {
        0 => {
            println!("the live site is as it was built");
            Ok(())
        }
        _ => Err(faults.join("\n").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(html: &str, headers: &[(&str, &str)]) -> Answer {
        let own = |(a, b): &(&str, &str)| (a.to_string(), b.to_string());
        Answer {
            status: 200,
            headers: headers.iter().map(own).collect(),
            body: html.into(),
        }
    }

    #[test]
    fn a_script_put_in_on_the_way_is_a_fault() {
        let built = "<p>a</p><script src=\"/a/x.js\"></script>";
        assert!(page_faults("/", &answer(built, &[]), built).is_empty());
        let more = format!("{built}<script>evil()</script>");
        let faults = page_faults("/", &answer(&more, &[]), built);
        assert!(faults[0].contains("evil()"), "{faults:?}");
        let cookie = answer(built, &[("set-cookie", "a=b")]);
        assert_eq!(page_faults("/", &cookie, built).len(), 1);
        assert_eq!(page_faults("/", &answer("other", &[]), built).len(), 1);
    }

    #[test]
    fn pages_travel_as_they_are_and_programs_may_be_packed() {
        let headers = include_str!("../../app/static/_headers");
        let rules: Vec<&str> = headers.split("\n\n").collect();
        let rule = |at: &str| *rules.iter().find(|r| r.lines().next() == Some(at)).unwrap();
        assert!(rule("/*").contains("no-transform"));
        for at in ["/a/*", "/sw.js", "/worker.js"] {
            assert!(rule(at).contains("  ! Cache-Control\n"), "{at}");
        }
        assert_eq!(headers.matches("no-transform").count(), 1);
    }

    #[test]
    fn only_the_preview_hosts_are_kept_from_search_engines() {
        let headers = include_str!("../../app/static/_headers");
        let mut at = "";
        let mut hidden = Vec::new();
        for line in headers.lines() {
            if !line.starts_with(' ') && !line.is_empty() {
                at = line;
            } else if line.to_lowercase().contains("x-robots-tag") {
                hidden.push(at);
            }
        }
        let expected = [
            "https://transfigure.pages.dev/*",
            "https://:version.transfigure.pages.dev/*",
        ];
        assert_eq!(hidden, expected);
    }
}
