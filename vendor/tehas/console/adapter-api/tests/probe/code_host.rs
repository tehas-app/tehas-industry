//! The probe host's `code-host` resource: each method of the world's,
//! asked of the site's code host handle. `download` and `archive` are
//! sinks, as `blueprints.fetch` is: the host's method reads the file from
//! the fake, keeps its bytes against the request it answers, and the probe
//! host's `http` gives them back when the shim sends that request.
//! `remote` answers the URL alone: the fake's credential stays here.

use tehas_adapter_api::bindings::tehas::adapter::http::Outbound;
use tehas_adapter_api::bindings::tehas::adapter::outcome as w;
use tehas_adapter_api::cross::{from, to};
use tehas_ports::{
    At, Branch, ChangeNo, ChangeToken, CodeHost, CommitId, Cursor, FileName, Login, RepoPath,
    Review, TagName, Verdict,
};
use wasmtime::component::{LinkerInstance, Resource, ResourceType};

use super::tickets::{bound, first, whole};
use super::{arg, got, twice_took, twice_whole, Ctx, HeldCodeHost, Host, Lie};

type Handles = Box<dyn CodeHost + Send>;
type H = Resource<HeldCodeHost>;

fn code_host<'a>(s: &'a mut Ctx<'_>, h: &H) -> wasmtime::Result<&'a mut Handles> {
    super::peek(s.data_mut())?;
    s.data_mut().handle::<Handles>(h.rep())
}

/// The request the probe host answers for a release file: what the shim
/// must send back, unchanged, to have the bytes.
pub fn download(tag: &str, file: &str, limit: &str) -> Outbound {
    Outbound {
        origin: "files".into(),
        method: "GET".into(),
        path: "/file/{tag}/{file}".into(),
        args: vec![("tag".into(), tag.into()), ("file".into(), file.into())],
        query: vec![("limit".into(), limit.into())],
        headers: vec![("accept".into(), "application/octet-stream".into())],
        body: None,
    }
}

/// The request the probe host answers for a tarball of a commit.
pub fn archive(at: &str, limit: &str) -> Outbound {
    Outbound {
        origin: "api".into(),
        method: "GET".into(),
        path: "/tarball/{commit}".into(),
        args: vec![("commit".into(), at.into())],
        query: vec![("limit".into(), limit.into())],
        headers: vec![("accept".into(), "application/x-gzip".into())],
        body: None,
    }
}

fn no(text: &str) -> wasmtime::Result<ChangeNo> {
    arg(from::nonzero(text).map(ChangeNo::from))
}

fn commit(text: String) -> wasmtime::Result<CommitId> {
    arg(CommitId::new(text).map_err(|_| from::MALFORMED))
}

fn tag(text: String) -> wasmtime::Result<TagName> {
    arg(TagName::new(text).map_err(|_| from::MALFORMED))
}

/// Links the `code-host` resource of the world into `i`.
pub fn link(i: &mut LinkerInstance<'_, Host>) -> wasmtime::Result<()> {
    i.resource(
        "code-host",
        ResourceType::host::<HeldCodeHost>(),
        |mut s: Ctx<'_>, rep| s.data_mut().drop_handle::<Handles>(rep),
    )?;
    i.func_wrap(
        "[static]code-host.open",
        |mut s: Ctx<'_>, (by, caller): (w::Actor, String)| {
            let opened =
                s.data_mut()
                    .open::<HeldCodeHost, Handles>(by, caller, |site, by, caller| {
                        site.code_host(by, caller)
                    })?;
            Ok((opened,))
        },
    )?;
    i.func_wrap(
        "[method]code-host.take-reports",
        |mut s: Ctx<'_>, (h,): (H,)| {
            let reports = code_host(&mut s, &h)?.take_reports();
            Ok((reports.iter().map(to::report).collect::<Vec<_>>(),))
        },
    )?;
    i.func_wrap(
        "[method]code-host.cite",
        |mut s: Ctx<'_>, (h, what): (H, w::Cite)| {
            let lie = s.data().lie().clone();
            let what = arg(from::cite(what))?;
            if let Lie::Cite(text) = lie {
                return Ok((text,));
            }
            Ok((code_host(&mut s, &h)?.cite(&what),))
        },
    )?;
    i.func_wrap(
        "[method]code-host.link",
        |mut s: Ctx<'_>, (h, what): (H, w::Cite)| {
            let lie = s.data().lie().clone();
            let what = arg(from::cite(what))?;
            if let Lie::Cite(text) = lie {
                return Ok((Some(text),));
            }
            let link = code_host(&mut s, &h)?.link(&what);
            Ok((link.map(|l| l.as_str().to_string()),))
        },
    )?;
    i.func_wrap("[method]code-host.facts", |mut s: Ctx<'_>, (h,): (H,)| {
        let answer = code_host(&mut s, &h)?.facts();
        Ok(got(answer, |f| to::facts(&f)))
    })?;
    i.func_wrap(
        "[method]code-host.branch",
        |mut s: Ctx<'_>, (h, name): (H, String)| {
            let name = arg(Branch::new(name).map_err(|_| from::MALFORMED))?;
            let answer = code_host(&mut s, &h)?.branch(&name);
            Ok(got(answer, |c| c.map(|c| c.as_str().to_string())))
        },
    )?;
    i.func_wrap(
        "[method]code-host.compare",
        |mut s: Ctx<'_>, (h, base, head): (H, String, String)| {
            let (base, head) = (commit(base)?, commit(head)?);
            let answer = code_host(&mut s, &h)?.compare(&base, &head);
            Ok(got(answer, |c| to::compared(&c)))
        },
    )?;
    i.func_wrap(
        "[method]code-host.file",
        |mut s: Ctx<'_>, (h, path, at, limit): (H, String, w::Rev, String)| {
            let path = arg(RepoPath::new(path).map_err(|_| from::MALFORMED))?;
            let at = arg(from::rev(at))?;
            let limit = arg(from::decimal(&limit))?;
            let lie = s.data().lie().clone();
            let answer = code_host(&mut s, &h)?.file(&path, &at, limit);
            if let Lie::File(bytes) = lie {
                return Ok((Ok(bytes),));
            }
            Ok(got(answer, |b| b))
        },
    )?;
    i.func_wrap(
        "[method]code-host.changes",
        |mut s: Ctx<'_>, (h, filter, b): (H, w::ChangeFilter, u32)| {
            let filter = arg(from::change_filter(filter))?;
            let lie = s.data().lie().clone();
            let answer = code_host(&mut s, &h)?.changes(&filter, bound(b)?);
            Ok(whole(twice_whole(&lie, answer), to::change_digest))
        },
    )?;
    i.func_wrap(
        "[method]code-host.change",
        |mut s: Ctx<'_>, (h, n, b): (H, String, u32)| {
            let lie = s.data().lie().clone();
            let answer = code_host(&mut s, &h)?.change(no(&n)?, bound(b)?);
            let answer = answer.map(|mut c| {
                if let Lie::Lists([files, reviews, comments]) = lie {
                    c.files = vec![c.files[0].clone(); files];
                    c.reviews = vec![Review::new(Verdict::Approved, At::new(1)); reviews];
                    c.comments = vec![c.comments[0].clone(); comments];
                }
                c
            });
            Ok(got(answer, |c| to::change(&c)))
        },
    )?;
    i.func_wrap(
        "[method]code-host.changed-files",
        |mut s: Ctx<'_>, (h, n, b): (H, String, u32)| {
            let lie = s.data().lie().clone();
            let answer = code_host(&mut s, &h)?.changed_files(no(&n)?, bound(b)?);
            Ok(whole(twice_whole(&lie, answer), to::changed_file))
        },
    )?;
    i.func_wrap(
        "[method]code-host.activity",
        |mut s: Ctx<'_>, (h, n, window): (H, String, w::Window)| {
            let window = arg(from::window(window))?;
            let lie = s.data().lie().clone();
            let answer = code_host(&mut s, &h)?.activity(no(&n)?, window);
            Ok(got(twice_took(&lie, answer), |t| to::took_change_event(&t)))
        },
    )?;
    i.func_wrap(
        "[method]code-host.reviews",
        |mut s: Ctx<'_>, (h, n, b): (H, String, u32)| {
            let lie = s.data().lie().clone();
            let answer = code_host(&mut s, &h)?.reviews(no(&n)?, bound(b)?);
            Ok(whole(twice_whole(&lie, answer), to::change_review))
        },
    )?;
    i.func_wrap(
        "[method]code-host.review-comments",
        |mut s: Ctx<'_>, (h, n, b): (H, String, u32)| {
            let lie = s.data().lie().clone();
            let answer = code_host(&mut s, &h)?.review_comments(no(&n)?, bound(b)?);
            Ok(whole(twice_whole(&lie, answer), to::review_comment))
        },
    )?;
    i.func_wrap(
        "[method]code-host.conversation",
        |mut s: Ctx<'_>, (h, n, b): (H, String, u32)| {
            let lie = s.data().lie().clone();
            let answer = code_host(&mut s, &h)?.conversation(no(&n)?, bound(b)?);
            Ok(whole(twice_whole(&lie, answer), to::comment))
        },
    )?;
    i.func_wrap(
        "[method]code-host.may-write",
        |mut s: Ctx<'_>, (h, who): (H, String)| {
            let answer = code_host(&mut s, &h)?.may_write(&Login::new(who));
            Ok(got(answer, |b| b))
        },
    )?;
    i.func_wrap(
        "[method]code-host.checks",
        |mut s: Ctx<'_>, (h, at, name): (H, String, Option<String>)| {
            let at = commit(at)?;
            let answer = code_host(&mut s, &h)?.checks(&at, name.as_deref());
            Ok(got(answer, |c| to::checks(&c)))
        },
    )?;
    i.func_wrap(
        "[method]code-host.branch-checks",
        |mut s: Ctx<'_>, (h, branch, name): (H, String, Option<String>)| {
            let branch = arg(Branch::new(branch).map_err(|_| from::MALFORMED))?;
            let answer = code_host(&mut s, &h)?.branch_checks(&branch, name.as_deref());
            Ok(got(answer, |found| {
                found.map(|(head, checks)| (head.as_str().to_string(), to::checks(&checks)))
            }))
        },
    )?;
    i.func_wrap(
        "[method]code-host.tags",
        |mut s: Ctx<'_>, (h, b): (H, u32)| {
            let lie = s.data().lie().clone();
            let answer = code_host(&mut s, &h)?.tags(bound(b)?);
            Ok(whole(twice_whole(&lie, answer), to::tag))
        },
    )?;
    i.func_wrap(
        "[method]code-host.recent-tags",
        |mut s: Ctx<'_>, (h, n): (H, u32)| {
            let lie = s.data().lie().clone();
            let answer = code_host(&mut s, &h)?.recent_tags(first(n)?);
            Ok(got(twice_took(&lie, answer), |t| to::took_tag(&t)))
        },
    )?;
    i.func_wrap(
        "[method]code-host.resolve-tag",
        |mut s: Ctx<'_>, (h, name): (H, String)| {
            let name = tag(name)?;
            let lie = s.data().lie().clone();
            let answer = code_host(&mut s, &h)?.resolve_tag(&name);
            if let Lie::ResolveTag(text) = lie {
                return Ok((Ok(text),));
            }
            Ok(got(answer, |c| c.as_str().to_string()))
        },
    )?;
    i.func_wrap(
        "[method]code-host.releases",
        |mut s: Ctx<'_>, (h, b): (H, u32)| {
            let lie = s.data().lie().clone();
            let answer = code_host(&mut s, &h)?.releases(bound(b)?);
            Ok(whole(twice_whole(&lie, answer), to::release))
        },
    )?;
    i.func_wrap(
        "[method]code-host.recent-releases",
        |mut s: Ctx<'_>, (h, n): (H, u32)| {
            let lie = s.data().lie().clone();
            let answer = code_host(&mut s, &h)?.recent_releases(first(n)?);
            Ok(got(twice_took(&lie, answer), |t| to::took_release(&t)))
        },
    )?;
    i.func_wrap(
        "[method]code-host.latest-release",
        |mut s: Ctx<'_>, (h,): (H,)| {
            let answer = code_host(&mut s, &h)?.latest_release();
            Ok(got(answer, |r| r.as_ref().map(to::release)))
        },
    )?;
    i.func_wrap(
        "[method]code-host.release",
        |mut s: Ctx<'_>, (h, name): (H, String)| {
            let name = tag(name)?;
            let answer = code_host(&mut s, &h)?.release(&name);
            Ok(got(answer, |r| to::release(&r)))
        },
    )?;
    i.func_wrap(
        "[method]code-host.download",
        |mut s: Ctx<'_>, (h, name, file, limit): (H, String, String, String)| {
            let most = arg(from::decimal(&limit))?;
            let tag_name = tag(name.clone())?;
            let file_name = arg(FileName::new(file.clone()).map_err(|_| from::MALFORMED))?;
            let mut bytes = Vec::new();
            let answer = code_host(&mut s, &h)?.download(&tag_name, &file_name, most, &mut bytes);
            let answer = answer.map(|()| {
                let req = download(&name, &file, &limit);
                s.data_mut().sunk.push((req.clone(), bytes));
                req
            });
            Ok(got(answer, |req| req))
        },
    )?;
    i.func_wrap(
        "[method]code-host.archive",
        |mut s: Ctx<'_>, (h, at, limit): (H, String, String)| {
            let most = arg(from::decimal(&limit))?;
            let commit_id = commit(at.clone())?;
            let mut bytes = Vec::new();
            let answer = code_host(&mut s, &h)?.archive(&commit_id, most, &mut bytes);
            let answer = answer.map(|()| {
                let req = archive(&at, &limit);
                s.data_mut().sunk.push((req.clone(), bytes));
                req
            });
            Ok(got(answer, |req| req))
        },
    )?;
    i.func_wrap(
        "[method]code-host.changed",
        |mut s: Ctx<'_>, (h, since): (H, Option<String>)| {
            let since = since.map(ChangeToken::new);
            let answer = code_host(&mut s, &h)?.changed(since.as_ref());
            Ok(got(answer, |(c, t)| (c, t.as_str().to_string())))
        },
    )?;
    i.func_wrap(
        "[method]code-host.delta",
        |mut s: Ctx<'_>, (h, cursor, b): (H, Option<String>, u32)| {
            let cursor = cursor.map(Cursor::new);
            let lie = s.data().lie().clone();
            let answer = code_host(&mut s, &h)?.delta(cursor.as_ref(), bound(b)?);
            let answer = answer.map(|mut d| {
                if let Lie::Page([changes, comments]) = lie {
                    d.changes = vec![d.changes[0].clone(); changes];
                    d.comments = vec![d.comments[0].clone(); comments];
                }
                d
            });
            Ok(got(answer, |d| to::change_delta(&d)))
        },
    )?;
    i.func_wrap(
        "[method]code-host.remote",
        |mut s: Ctx<'_>, (h, access): (H, w::Access)| {
            let lie = s.data().lie().clone();
            let answer = code_host(&mut s, &h)?.remote(from::access(access));
            if let Lie::Remote(text) = lie {
                return Ok((Ok(text),));
            }
            Ok(got(answer, |r| r.url.as_str().to_string()))
        },
    )?;
    Ok(())
}
