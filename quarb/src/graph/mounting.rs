//! Mounting in a live session: what a mount line does to the sources
//! that stand (the user's rulings of 2026-12-01).
//!
//! A session's sources are one **apex mount**, a source with no name
//! whose root is the session's root, or **named mounts**, each a
//! child of the one root. The two do not mix:
//!
//! - a mount over an apex mount drops the apex ("any mount after an
//!   apex mount drops the apex with a warning"): the source leaves
//!   the session, and what the new mount gives stands in its place
//!   (APEX_DROPPED);
//! - named mounts accumulate, and a source with no name beside them
//!   takes its file's name, as on a command line;
//! - a mount under a name that stands takes that mount's place
//!   (MOUNT_REPLACED), and one that leaves its target out
//!   (`lib=?null=NA`, or `?null=NA` for the one source) is the source
//!   that stands, read again under those options: it says nothing.
//!
//! The rules are written once, over names and targets alone, for the
//! terminal's session, the browser's and the notebook's: each host
//! keeps its sources its own way (files, fetched texts, Python
//! objects) and asks here what stands after a line.

use crate::target::Target;
use crate::{Diagnostic, MountString};

/// A source as a session holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing {
    /// Its name, where it has one. `None` is the apex mount when the
    /// source stands alone; beside others a source always has a name.
    pub name: Option<String>,
    /// Its target as an opener takes it: readings, path, options.
    /// It prints masked; an opener asks for `target.raw()`.
    pub target: Target,
}

/// What a host knows that the rules do not.
pub struct Host<'a> {
    /// The name a target with none takes beside other sources (a
    /// file's stem); `None` where the target gives none (a scheme's
    /// own target), and the mount then needs a written name.
    pub default_name: &'a dyn Fn(&str) -> Option<String>,
    /// A standing target under other options: the options it carried
    /// set aside, these in their place (none where the text is
    /// empty). A host that opens database URLs keeps the driver's
    /// own parameters here.
    pub under_options: &'a dyn Fn(&str, &str) -> String,
}

/// A target's path under other options, by the text alone: the
/// options open at the first `?`.
pub fn under_options(target: &str, options: &str) -> String {
    let (path, _) = crate::target_and_options(target);
    if options.is_empty() {
        path.to_string()
    } else {
        format!("{path}?{options}")
    }
}

/// Where a source that stands after a mount line comes from: a host
/// that holds what it has loaded (a browser's fetched texts) keeps,
/// reads again or asks for each by this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// It stood before the line, at this place, and stands as it
    /// stood: name and target.
    Kept(usize),
    /// It stood before the line, at this place, and is read again
    /// under other options.
    Reread(usize),
    /// The line brought it: this one of the line's mount strings.
    Brought(usize),
}

/// The sources of a session after a mount line.
#[derive(Debug, Clone, PartialEq)]
pub struct Mounting {
    /// What stands now, in order.
    pub sources: Vec<Standing>,
    /// Where each comes from.
    pub origin: Vec<Origin>,
    /// What the line is told: the drop of an apex mount, a mount
    /// that took another's place (warnings), and that the sources
    /// which stay were read again (an info, SOURCES_REMOUNTED).
    pub warnings: Vec<Diagnostic>,
    /// The sources that stood before the line and stay, by name: a
    /// host builds its tree anew from all its sources at every change
    /// of them, so these were read again (the user's ruling of
    /// 2026-12-01: said in the session's own line, `mounted: /a, /b,
    /// /c (read again: /a, /b)`, and as an info). Empty where the
    /// line left nothing standing that was there before.
    pub read_again: Vec<String>,
}

/// ` (read again: /a, /b)`, what a host's status line says after
/// where the sources stand; empty where none was read again.
pub fn read_again_said(names: &[String]) -> String {
    if names.is_empty() {
        return String::new();
    }
    format!(
        " (read again: {})",
        names
            .iter()
            .map(|n| format!("/{n}"))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// The sources a line left standing as they stood, and the info that
/// says they were read again.
fn told_read_again(
    sources: &[Standing],
    origin: &[Origin],
    site: &str,
    host: &Host,
    warnings: &mut Vec<Diagnostic>,
) -> Vec<String> {
    let names: Vec<String> = sources
        .iter()
        .zip(origin)
        .filter(|(_, o)| matches!(o, Origin::Kept(_)))
        .map(|(s, _)| name_of(s, host).unwrap_or_default())
        .collect();
    warnings.extend(read_again_info(&names, site));
    names
}

/// The info that says the sources named were read again
/// (SOURCES_REMOUNTED), under the line's site; none where no source
/// was. One text for every host: the plan of a mount line makes it,
/// and a host that reads a source again by its own means says the
/// same (the browser session's `mount NAME=?options`, which said
/// nothing where quai said this line).
pub fn read_again_info(names: &[String], site: &str) -> Option<Diagnostic> {
    if names.is_empty() {
        return None;
    }
    let listed = names
        .iter()
        .map(|n| format!("/{n}"))
        .collect::<Vec<_>>()
        .join(", ");
    Some(Diagnostic::info(
        crate::diagnostic::SOURCES_REMOUNTED,
        site,
        format!(
            "{listed} read again: a line that changes the sources reads every source that \
             stands"
        ),
    ))
}

/// The clause SOURCES_REMOUNTED carries where the session's memory
/// holds values with origins (the user's ruling of 2026-12-08,
/// AS159): the sources were read again, the nodes those origins name
/// are gone, and the values answer none. Added by the host, which
/// knows its memory, to the info the line's plan made.
pub fn say_origins_lost(warnings: &mut [Diagnostic]) {
    for d in warnings
        .iter_mut()
        .filter(|d| d.code == crate::diagnostic::SOURCES_REMOUNTED)
    {
        d.message
            .push_str(", and the values in the session's memory answer no origins after it");
    }
}

/// What `remount` is told where the session's memory holds values
/// with origins (the user's ruling of 2026-12-19, AS170: "(a) as
/// recommended"): reading the sources again is the line's own work
/// and is not told of it, and that the values answer no origins
/// after it is, under the same code. One text for every host, with
/// the line as its site.
pub fn origins_lost_info(site: &str) -> Diagnostic {
    Diagnostic::info(crate::diagnostic::SOURCES_REMOUNTED, site, ORIGINS_LOST)
}

/// `remount`'s line of the origins ([`origins_lost_info`]).
const ORIGINS_LOST: &str =
    "the values in the session's memory answer no origins after the sources are read again";

/// Whether what a line is told holds `remount`'s line of the
/// origins already: a host that adds the clause to every line that
/// read the sources again ([`say_origins_lost`]) leaves that one as
/// it is.
pub fn tells_origins_lost(warnings: &[Diagnostic]) -> bool {
    warnings
        .iter()
        .any(|d| d.code == crate::diagnostic::SOURCES_REMOUNTED && d.message == ORIGINS_LOST)
}

impl Mounting {
    /// Whether what stands is an apex mount.
    pub fn is_apex(&self) -> bool {
        is_apex(&self.sources)
    }
}

/// Whether these sources are an apex mount: one, with no name.
pub fn is_apex(sources: &[Standing]) -> bool {
    matches!(sources, [one] if one.name.is_none())
}

fn names(sources: &[Standing], host: &Host) -> String {
    sources
        .iter()
        .map(|s| name_of(s, host).unwrap_or_default())
        .collect::<Vec<_>>()
        .join(", ")
}

fn name_of(s: &Standing, host: &Host) -> Option<String> {
    s.name
        .clone()
        .or_else(|| (host.default_name)(s.target.raw()))
}

/// A target's path, its options set aside: what tells one source
/// from another under a name. A URL is itself whole (its query is
/// its own).
fn path_of(target: &str) -> &str {
    if target.contains("://") {
        target
    } else {
        crate::target_and_options(target).0
    }
}

/// Apply a mount line's strings, in the order written, to the
/// sources that stand. Refused, nothing changes: the host holds what
/// it held, and tells the sentence its own way (these refusals bear
/// no code: each host told them as a plain line before the rules
/// were written once, and they are told so still).
pub fn mount_into(
    standing: &[Standing],
    incoming: &[MountString],
    host: &Host,
) -> Result<Mounting, String> {
    // (a refusal quotes the target it refuses, and its words pass
    // through the mask as an error's do: these bear no code and are
    // no `QuarbError`, so the mask is asked here)
    let refused = |why: String| crate::target::masked(&why).into_owned();
    let mut now: Vec<(Standing, Origin)> = standing
        .iter()
        .cloned()
        .enumerate()
        .map(|(at, s)| (s, Origin::Kept(at)))
        .collect();
    let mut warnings = Vec::new();
    // how many of the line's strings bring a source: several brought
    // at once are named mounts, each under its own name
    let brought = incoming
        .iter()
        .filter(|m| !m.target.raw().starts_with('?'))
        .count();
    for (nth, string) in incoming.iter().enumerate() {
        let current: Vec<Standing> = now.iter().map(|(s, _)| s.clone()).collect();
        // the source that stands, read again under other options
        if let Some(options) = string.target.raw().strip_prefix('?') {
            let at = match &string.name {
                None => {
                    if now.len() != 1 {
                        return Err(refused(format!(
                            "name the source to re-read, 'mount NAME={}'; the sources: {}",
                            string.target,
                            names(&current, host)
                        )));
                    }
                    0
                }
                Some(name) => current
                    .iter()
                    .position(|s| name_of(s, host).as_deref() == Some(name.as_str()))
                    .ok_or_else(|| {
                        refused(format!(
                            "no source is mounted as '{name}'; the sources: {}",
                            names(&current, host)
                        ))
                    })?,
            };
            now[at].0.target = Target::new((host.under_options)(now[at].0.target.raw(), options));
            now[at].1 = match now[at].1 {
                Origin::Kept(was) | Origin::Reread(was) => Origin::Reread(was),
                brought => brought,
            };
            continue;
        }
        // a source brought
        if is_apex(&current) {
            let apex = current[0].clone();
            if string.name.is_none()
                && brought == 1
                && path_of(string.target.raw()) == path_of(apex.target.raw())
            {
                // the apex mount's own source, mounted again with no
                // name: it is read again where it stands
                now[0] = (
                    Standing {
                        name: None,
                        target: string.target.clone(),
                    },
                    Origin::Brought(nth),
                );
                continue;
            }
            now.clear();
            // the same source brought back under a name by this line
            let back = incoming.iter().find(|m| {
                !m.target.raw().starts_with('?')
                    && path_of(m.target.raw()) == path_of(apex.target.raw())
            });
            let message = match back {
                Some(m) => {
                    let name = m
                        .name
                        .clone()
                        .or_else(|| (host.default_name)(m.target.raw()))
                        .unwrap_or_default();
                    format!(
                        "'{}' stood at the root with no name, an apex mount, and an apex mount \
                         stands alone: it is mounted as /{name} now, and the paths that opened \
                         at its root open at /{name}",
                        apex.target
                    )
                }
                None => {
                    let named = |target: &Target, written: &Option<String>| {
                        let name = written
                            .clone()
                            .or_else(|| (host.default_name)(target.raw()))
                            .unwrap_or_else(|| "NAME".to_string());
                        format!("{name}={target}")
                    };
                    let both = std::iter::once(named(&apex.target, &None))
                        .chain(
                            incoming
                                .iter()
                                .filter(|m| !m.target.raw().starts_with('?'))
                                .map(|m| named(&m.target, &m.name)),
                        )
                        .collect::<Vec<_>>()
                        .join(" ");
                    format!(
                        "'{}' stood at the root with no name, an apex mount, and left the \
                         session: an apex mount stands alone, and '{}' was mounted over it; to \
                         have both, 'mount {both}'",
                        apex.target, string
                    )
                }
            };
            warnings.push(Diagnostic::warning(
                crate::diagnostic::APEX_DROPPED,
                string.to_string(),
                message,
            ));
        }
        if now.is_empty() && brought == 1 {
            // the one source of the session: an apex mount where it
            // has no name, a named mount alone where it has one
            now.push((
                Standing {
                    name: string.name.clone(),
                    target: string.target.clone(),
                },
                Origin::Brought(nth),
            ));
            continue;
        }
        // among named mounts: a source with no name takes its file's
        let name = match &string.name {
            Some(name) => name.clone(),
            None => (host.default_name)(string.target.raw()).ok_or_else(|| {
                refused(format!(
                    "'{}' gives no name to mount it under beside the other sources: write one, \
                     'NAME={}'",
                    string.target, string.target
                ))
            })?,
        };
        let current: Vec<Standing> = now.iter().map(|(s, _)| s.clone()).collect();
        let source = Standing {
            name: Some(name.clone()),
            target: string.target.clone(),
        };
        match current
            .iter()
            .position(|s| name_of(s, host).as_deref() == Some(name.as_str()))
        {
            Some(at) => {
                let old = &current[at];
                if path_of(old.target.raw()) != path_of(string.target.raw()) {
                    warnings.push(Diagnostic::warning(
                        crate::diagnostic::MOUNT_REPLACED,
                        string.to_string(),
                        format!(
                            "/{name} was '{}' and is '{}' now: a mount under a name that stands \
                             takes that mount's place; under another name both stand",
                            old.target, string.target
                        ),
                    ));
                }
                now[at] = (source, Origin::Brought(nth));
            }
            None => now.push((source, Origin::Brought(nth))),
        }
    }
    // beside others every source has its name written
    if now.len() > 1 {
        for (s, _) in &mut now {
            if s.name.is_none() {
                let name = (host.default_name)(s.target.raw()).ok_or_else(|| {
                    refused(format!(
                        "'{}' gives no name to mount it under beside the other sources: write \
                         one, 'NAME={}'",
                        s.target, s.target
                    ))
                })?;
                s.name = Some(name);
            }
        }
    }
    let (sources, origin): (Vec<Standing>, Vec<Origin>) = now.into_iter().unzip();
    // the line changed the sources where it brought one or read one
    // again; what stood beside it and stays was read again with it
    let changed = origin.iter().any(|o| !matches!(o, Origin::Kept(_)));
    let site = incoming
        .first()
        .map(MountString::to_string)
        .unwrap_or_default();
    let read_again = if changed {
        told_read_again(&sources, &origin, &site, host, &mut warnings)
    } else {
        Vec::new()
    };
    Ok(Mounting {
        sources,
        origin,
        warnings,
        read_again,
    })
}

/// Take named mounts away, `unmount NAME …` (the user's ruling of
/// 2026-12-01). Every name is held before any leaves: a name that
/// mounts nothing refuses the line, and nothing changes. An apex
/// mount has no name and is not unmounted: a mount over it takes its
/// place. What is left stands as it stood, a single named mount at
/// its name still; the last one taken away leaves a session with no
/// source, as one started with none, and the next source mounted
/// with no name is an apex mount.
pub fn unmount_from(
    standing: &[Standing],
    gone: &[String],
    host: &Host,
) -> Result<Mounting, String> {
    if standing.is_empty() {
        return Err("nothing is mounted".to_string());
    }
    if is_apex(standing) {
        return Err(
            "the session's source is an apex mount and has no name; a mount over it takes \
             its place ('mount NAME=TARGET')"
                .to_string(),
        );
    }
    if gone.is_empty() {
        return Err(format!(
            "unmount takes the names of the mounts to take away, 'unmount NAME'; the sources: {}",
            names(standing, host)
        ));
    }
    let named = |s: &Standing| name_of(s, host).unwrap_or_default();
    for name in gone {
        if !standing.iter().any(|s| named(s) == *name) {
            return Err(format!(
                "no source is mounted as '{name}'; the sources: {}",
                names(standing, host)
            ));
        }
    }
    // What is left stands under its name, written: a source that took
    // its file's name beside the others (one of several a command
    // line gave) is a named mount, and stays one when it is the last.
    // (Left with no name it stood alone as an apex mount.)
    let (sources, origin): (Vec<Standing>, Vec<Origin>) = standing
        .iter()
        .enumerate()
        .filter(|(_, s)| !gone.contains(&named(s)))
        .map(|(at, s)| {
            let kept = Standing {
                name: Some(named(s)),
                target: s.target.clone(),
            };
            (kept, Origin::Kept(at))
        })
        .unzip();
    let mut warnings = Vec::new();
    let read_again = told_read_again(&sources, &origin, "unmount", host, &mut warnings);
    Ok(Mounting {
        sources,
        origin,
        warnings,
        read_again,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stem(target: &str) -> Option<String> {
        let path = crate::target_and_options(target).0;
        if path.contains("://") {
            return None;
        }
        std::path::Path::new(path)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
    }

    fn host() -> Host<'static> {
        Host {
            default_name: &stem,
            under_options: &under_options,
        }
    }

    fn st(name: Option<&str>, target: &str) -> Standing {
        Standing {
            name: name.map(str::to_string),
            target: target.into(),
        }
    }

    fn line(strings: &[&str]) -> Vec<MountString> {
        strings
            .iter()
            .map(|s| crate::read_mount_string(s, &|_| true).unwrap())
            .collect()
    }

    /// The codes of what a line is warned of (the info that sources
    /// were read again set aside).
    fn warned(m: &Mounting) -> Vec<&str> {
        m.warnings
            .iter()
            .filter(|d| d.severity != crate::diagnostic::Severity::Info)
            .map(|d| d.code.as_str())
            .collect()
    }

    fn shown(m: &Mounting) -> Vec<String> {
        m.sources
            .iter()
            .map(|s| match &s.name {
                Some(n) => format!("{n}={}", s.target.raw()),
                None => s.target.raw().to_string(),
            })
            .collect()
    }

    #[test]
    fn the_first_source_is_the_apex_or_a_named_mount() {
        let m = mount_into(&[], &line(&["shelf.json"]), &host()).unwrap();
        assert_eq!(shown(&m), ["shelf.json"]);
        assert!(m.is_apex());
        assert!(m.warnings.is_empty());
        let m = mount_into(&[], &line(&["lib=shelf.json"]), &host()).unwrap();
        assert_eq!(shown(&m), ["lib=shelf.json"]);
        assert!(!m.is_apex());
        // several at once are named mounts, each by its file
        let m = mount_into(&[], &line(&["shelf.json", "authors.csv"]), &host()).unwrap();
        assert_eq!(shown(&m), ["shelf=shelf.json", "authors=authors.csv"]);
    }

    #[test]
    fn a_mount_over_an_apex_drops_it_and_says_how_to_have_both() {
        let apex = [st(None, "shelf.json")];
        let m = mount_into(&apex, &line(&["authors.csv"]), &host()).unwrap();
        // what stands is what the new mount gives: an apex again
        assert_eq!(shown(&m), ["authors.csv"]);
        assert_eq!(m.origin, [Origin::Brought(0)]);
        assert_eq!(m.warnings.len(), 1);
        let w = &m.warnings[0];
        assert_eq!(w.code, crate::diagnostic::APEX_DROPPED);
        assert_eq!(
            w.message,
            "'shelf.json' stood at the root with no name, an apex mount, and left the session: \
             an apex mount stands alone, and 'authors.csv' was mounted over it; to have both, \
             'mount shelf=shelf.json authors=authors.csv'"
        );
        // a named mount over it: the same drop
        let m = mount_into(&apex, &line(&["a=authors.csv"]), &host()).unwrap();
        assert_eq!(shown(&m), ["a=authors.csv"]);
        assert!(
            m.warnings[0]
                .message
                .ends_with("'mount shelf=shelf.json a=authors.csv'")
        );
        // the line that mounts both: the source is back under its
        // name, and the warning says where it stands
        let m = mount_into(
            &apex,
            &line(&["shelf=shelf.json", "authors=authors.csv"]),
            &host(),
        )
        .unwrap();
        assert_eq!(shown(&m), ["shelf=shelf.json", "authors=authors.csv"]);
        assert_eq!(m.warnings.len(), 1);
        assert_eq!(
            m.warnings[0].message,
            "'shelf.json' stood at the root with no name, an apex mount, and an apex mount \
             stands alone: it is mounted as /shelf now, and the paths that opened at its root \
             open at /shelf"
        );
    }

    #[test]
    fn the_apex_source_mounted_again_is_read_again() {
        let apex = [st(None, "shelf.json")];
        let m = mount_into(&apex, &line(&["shelf.json"]), &host()).unwrap();
        assert_eq!(shown(&m), ["shelf.json"]);
        assert_eq!(m.origin, [Origin::Brought(0)]);
        assert!(m.warnings.is_empty());
        let m = mount_into(&apex, &line(&["?null=NA"]), &host()).unwrap();
        assert_eq!(shown(&m), ["shelf.json?null=NA"]);
        assert_eq!(m.origin, [Origin::Reread(0)]);
        assert!(m.is_apex());
        assert!(m.warnings.is_empty());
        // and back to no options
        let m = mount_into(&m.sources, &line(&["?"]), &host()).unwrap();
        assert_eq!(shown(&m), ["shelf.json"]);
    }

    #[test]
    fn named_mounts_accumulate_and_a_standing_name_is_replaced() {
        let two = [
            st(Some("lib"), "shelf.json"),
            st(Some("authors"), "authors.csv"),
        ];
        let m = mount_into(&two, &line(&["ports.json"]), &host()).unwrap();
        assert_eq!(
            shown(&m),
            ["lib=shelf.json", "authors=authors.csv", "ports=ports.json"]
        );
        assert_eq!(
            m.origin,
            [Origin::Kept(0), Origin::Kept(1), Origin::Brought(0)]
        );
        // what stood and stays was read again: said, as an info
        assert_eq!(m.read_again, ["lib", "authors"]);
        assert_eq!(
            read_again_said(&m.read_again),
            " (read again: /lib, /authors)"
        );
        assert_eq!(m.warnings.len(), 1);
        assert_eq!(m.warnings[0].code, crate::diagnostic::SOURCES_REMOUNTED);
        assert_eq!(m.warnings[0].severity, crate::diagnostic::Severity::Info);
        assert_eq!(
            m.warnings[0].message,
            "/lib, /authors read again: a line that changes the sources reads every source \
             that stands"
        );
        // a target written under a name that stands
        let m = mount_into(&two, &line(&["lib=other.json"]), &host()).unwrap();
        assert_eq!(shown(&m), ["lib=other.json", "authors=authors.csv"]);
        assert_eq!(m.origin, [Origin::Brought(0), Origin::Kept(1)]);
        assert_eq!(m.read_again, ["authors"]);
        assert_eq!(m.warnings[0].code, crate::diagnostic::MOUNT_REPLACED);
        assert_eq!(
            m.warnings[0].message,
            "/lib was 'shelf.json' and is 'other.json' now: a mount under a name that stands \
             takes that mount's place; under another name both stand"
        );
        // a source with no name whose file's name stands: the same
        let m = mount_into(&two, &line(&["archive/authors.csv"]), &host()).unwrap();
        assert_eq!(shown(&m), ["lib=shelf.json", "authors=archive/authors.csv"]);
        assert_eq!(warned(&m), [crate::diagnostic::MOUNT_REPLACED]);
        // the target left out, or written again: the source that
        // stands, read again; nothing is said
        let m = mount_into(&two, &line(&["lib=?null=NA"]), &host()).unwrap();
        assert_eq!(shown(&m), ["lib=shelf.json?null=NA", "authors=authors.csv"]);
        assert_eq!(m.origin, [Origin::Reread(0), Origin::Kept(1)]);
        assert!(warned(&m).is_empty());
        let m = mount_into(&two, &line(&["lib=shelf.json?null=NA"]), &host()).unwrap();
        assert!(warned(&m).is_empty());
    }

    #[test]
    fn unmount_takes_named_mounts_away() {
        let three = [
            st(Some("lib"), "shelf.json"),
            st(Some("authors"), "authors.csv"),
            st(Some("ports"), "ports.json"),
        ];
        let gone = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let m = unmount_from(&three, &gone(&["authors"]), &host()).unwrap();
        assert_eq!(shown(&m), ["lib=shelf.json", "ports=ports.json"]);
        assert_eq!(m.origin, [Origin::Kept(0), Origin::Kept(2)]);
        assert!(warned(&m).is_empty());
        assert_eq!(m.read_again, ["lib", "ports"]);
        // several in a line; one left stays a named mount
        let m = unmount_from(&three, &gone(&["ports", "lib"]), &host()).unwrap();
        assert_eq!(shown(&m), ["authors=authors.csv"]);
        assert!(!m.is_apex());
        // and so does one that had taken its file's name beside the
        // others (two sources a command line gave with no names)
        let two = [st(None, "shelf.json"), st(None, "authors.csv")];
        let m = unmount_from(&two, &gone(&["shelf"]), &host()).unwrap();
        assert_eq!(shown(&m), ["authors=authors.csv"]);
        assert!(!m.is_apex());
        // the last one away: no source, and the next with no name is
        // an apex mount
        let m = unmount_from(&m.sources, &gone(&["authors"]), &host()).unwrap();
        assert!(m.sources.is_empty());
        let m = mount_into(&m.sources, &line(&["shelf.json"]), &host()).unwrap();
        assert!(m.is_apex());
        // refused, nothing leaves: a name that mounts nothing, no
        // name, an apex mount, nothing mounted
        assert_eq!(
            unmount_from(&three, &gone(&["lib", "wheat"]), &host()).unwrap_err(),
            "no source is mounted as 'wheat'; the sources: lib, authors, ports"
        );
        assert_eq!(
            unmount_from(&three, &[], &host()).unwrap_err(),
            "unmount takes the names of the mounts to take away, 'unmount NAME'; the sources: \
             lib, authors, ports"
        );
        assert_eq!(
            unmount_from(&[st(None, "shelf.json")], &gone(&["shelf"]), &host()).unwrap_err(),
            "the session's source is an apex mount and has no name; a mount over it takes its \
             place ('mount NAME=TARGET')"
        );
        assert_eq!(
            unmount_from(&[], &gone(&["lib"]), &host()).unwrap_err(),
            "nothing is mounted"
        );
    }

    #[test]
    fn what_a_line_is_refused_for() {
        let two = [
            st(Some("lib"), "shelf.json"),
            st(Some("authors"), "authors.csv"),
        ];
        let e = mount_into(&two, &line(&["?null=NA"]), &host()).unwrap_err();
        assert_eq!(
            e,
            "name the source to re-read, 'mount NAME=?null=NA'; the sources: lib, authors"
        );
        let e = mount_into(&two, &line(&["wheat=?null=NA"]), &host()).unwrap_err();
        assert_eq!(
            e,
            "no source is mounted as 'wheat'; the sources: lib, authors"
        );
        let e = mount_into(&two, &line(&["https://example.org/more.csv"]), &host()).unwrap_err();
        assert_eq!(
            e,
            "'https://example.org/more.csv' gives no name to mount it under beside the other \
             sources: write one, 'NAME=https://example.org/more.csv'"
        );
    }
}
