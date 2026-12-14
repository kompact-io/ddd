//! Identity and chat against a real server: members chatting, and coping
//! with what the server drops, replays or alters. A test stands between
//! client and server where the server itself won't misbehave.

use ddd_client::http::Http;
use ddd_client::patterns::capability::{ReadCap, Seed, WriteCap};
use ddd_client::patterns::chat::{
    Body, Chat, ChatCert, Fetch, Fetched, Invite, Message, Missing, Sending,
};
use ddd_client::patterns::identity::Id;
use ddd_client::patterns::read_sharing::{self, Link};
use ddd_client::patterns::{Error, Operation, Step, pointer};
use ddd_client::proto::{self, Method, Request, Response};

use super::patterns::nonce;
use super::{Server, T0, caps, key};

/// One member's client: their chat, and their own transport to its server.
struct Client {
    chat: Chat,
    http: Http,
}

impl Client {
    fn new(chat: Chat) -> Client {
        let http = Http::new(&chat.server).unwrap();
        Client { chat, http }
    }

    /// Send `text` and record it: its `n`.
    fn send(&mut self, s: &Server, text: &str) -> u64 {
        let op = self.chat.send(caps(), text, s.now(), [nonce(), nonce()]);
        let sent = self.http.run(op.unwrap()).unwrap();
        self.chat.record_sent(&sent);
        sent.message.n
    }

    /// Read the one other member, at most `limit` messages, through `via`
    /// (which may change each response), and record it.
    fn fetch_via(
        &mut self,
        s: &Server,
        limit: usize,
        via: impl FnMut(&Request, Response) -> Response,
    ) -> Fetched {
        let author = self.chat.members[0].cert.author;
        let op = self.chat.fetch(&author, caps(), s.now(), limit).unwrap();
        let f = run_via(&self.http, op, via).unwrap();
        assert!(self.chat.record(&f));
        f
    }

    fn fetch(&mut self, s: &Server, limit: usize) -> Fetched {
        self.fetch_via(s, limit, |_, r| r)
    }

    /// Read the one other member: their new messages' texts, all there.
    fn receive(&mut self, s: &Server) -> Vec<String> {
        let f = self.fetch(s, 100);
        let clean = !f.restarted && f.missed == 0 && f.bad.is_none();
        assert!(
            clean && matches!(f.missing, None | Some(Missing::Ref)),
            "{f:?}"
        );
        texts(&f)
    }

    fn held_n(&self) -> Option<u64> {
        self.chat.members[0].held.map(|h| h.n)
    }
}

fn texts(f: &Fetched) -> Vec<String> {
    f.messages.iter().filter_map(Message::text).collect()
}

/// Run `op`, passing each response through `via` first.
fn run_via<O: Operation>(
    http: &Http,
    mut op: O,
    mut via: impl FnMut(&Request, Response) -> Response,
) -> Result<O::Output, Error> {
    loop {
        let req = op.request();
        let resp = via(&req, http.send(req.clone()).unwrap());
        match op.read(&resp)? {
            Step::Next(next) => op = next,
            Step::Done(out) => return Ok(out),
        }
    }
}

/// One request of `op`; it must go on.
fn step<O: Operation>(http: &Http, op: O) -> O {
    let resp = http.send(op.request()).unwrap();
    match op.read(&resp) {
        Ok(Step::Next(op)) => op,
        _ => panic!("finished early"),
    }
}

fn is_blob(req: &Request) -> bool {
    req.method == Method::Get && req.path.starts_with("/ddd/v1/b/")
}

/// Alice and Bob, each with the other as an accepted member.
fn pair(s: &Server) -> (Id, Client, Id, Client) {
    let (alice, bob) = (Id { key: key(1) }, Id { key: key(2) });
    let mut a = Client::new(Chat::start(&alice, Seed([7; 32]), s.base.clone()));
    let b = Client::new(Chat::join(&bob, &a.chat.invite(false), s.base.clone(), None).unwrap());
    a.chat.accept(b.chat.cert).unwrap();
    (alice, a, bob, b)
}

#[test]
fn two_members_chat() {
    let s = Server::start();
    let (alice, mut a, bob, mut b) = pair(&s);
    assert_eq!(a.chat.members[0].cert.id, bob.key.verifying_key());
    assert_eq!(b.chat.members[0].cert.id, alice.key.verifying_key());

    // Nothing written yet.
    assert!(a.receive(&s).is_empty());
    assert_eq!(a.send(&s, "hello **Bob**"), 0);
    assert_eq!(a.send(&s, "second"), 1);
    b.send(&s, "hi *Alice*");
    assert_eq!(b.receive(&s), ["hello **Bob**", "second"]);
    assert_eq!(a.receive(&s), ["hi *Alice*"]);
    // Only what's new; the chat's state as bytes carries what's held.
    assert!(b.receive(&s).is_empty());
    b.chat = Chat::from_bytes(&bob, &b.chat.to_bytes()).unwrap();
    a.chat = Chat::from_bytes(&alice, &a.chat.to_bytes()).unwrap();
    assert_eq!(a.send(&s, "third"), 2);
    assert_eq!(b.receive(&s), ["third"]);

    // A message over the blob size is refused, and nothing is sent.
    let long = "λ".repeat(500);
    let e = a.chat.send(caps(), &long, s.now(), [nonce(), nonce()]);
    assert_eq!(e.err(), Some(Error::TooLarge));
    // Invalid UTF-8 is read lossily.
    let op = Sending::new(
        a.chat.me.clone(),
        caps(),
        a.chat.sent,
        Body::Text(b"caf\xc3".into()),
        s.now(),
        [nonce(), nonce()],
    );
    a.chat.record_sent(&a.http.run(op.unwrap()).unwrap());
    assert_eq!(b.receive(&s), ["caf\u{fffd}"]);

    // Two readers of one chat state: only the first records what it read.
    let author = a.chat.me.author();
    let f1 = b
        .http
        .run(b.chat.fetch(&author, caps(), s.now(), 9).unwrap());
    a.send(&s, "fifth");
    let f2 = b
        .http
        .run(b.chat.fetch(&author, caps(), s.now(), 9).unwrap());
    assert!(b.chat.record(&f2.unwrap()));
    assert!(!b.chat.record(&f1.unwrap()));

    // The server sees authors only: no identity owns a ref.
    assert_eq!(s.get_ref(&alice.key.verifying_key()), Ok(None));
    assert!(s.get_ref(&author).unwrap().is_some());
    // Under another seed, Alice's ref doesn't open: bad, not an error.
    let wrong = ReadCap {
        key: author,
        seed: Seed([8; 32]),
    };
    let f = s
        .http
        .run(Fetch::new(wrong, caps(), s.now(), None, 9))
        .unwrap();
    assert_eq!((f.bad, f.messages.len()), (Some(Error::Open), 0));
}

/// Past the limit, an expired message, an expired ref (carrying on from
/// `sent`), and lost state (a restart).
#[test]
fn missed_expired_and_restarted() {
    let s = Server::start();
    let (alice, mut a, _, mut b) = pair(&s);
    for i in 0..4 {
        a.send(&s, &format!("m{i}"));
    }
    let f = b.fetch(&s, 2);
    assert_eq!((texts(&f), f.missed), (vec!["m2".into(), "m3".into()], 2));

    // m4's blob expires before m5's ref does.
    a.send(&s, "m4");
    s.set_now(T0 + 500);
    a.send(&s, "m5");
    s.set_now(T0 + 950);
    let f = b.fetch(&s, 100);
    assert_eq!(
        (texts(&f), f.missed, f.restarted),
        (vec!["m5".into()], 1, false)
    );

    // Alice's ref expires: nothing new, quietly; Bob keeps what he holds.
    s.set_now(T0 + 2000);
    let f = b.fetch(&s, 100);
    assert_eq!(
        (f.missing, f.messages.len(), b.held_n()),
        (Some(Missing::Ref), 0, Some(5))
    );
    // Alice carries on from `sent`: her new message names m5.
    assert_eq!(a.send(&s, "m6"), 6);
    assert_eq!(b.receive(&s), ["m6"]);

    // Alice loses her state; her ref is still there, and gives `n` back.
    let mut a =
        Client::new(Chat::join(&alice, &b.chat.invite(false), s.base.clone(), None).unwrap());
    assert_eq!(a.send(&s, "m7"), 7);
    assert_eq!(b.receive(&s), ["m7"]);
    // Lost again, after her ref expired: she begins at 0, later, and Bob
    // is told she restarted.
    s.set_now(T0 + 4000);
    let mut a =
        Client::new(Chat::join(&alice, &b.chat.invite(false), s.base.clone(), None).unwrap());
    assert_eq!(a.send(&s, "again"), 0);
    a.send(&s, "and again");
    let f = b.fetch(&s, 100);
    assert_eq!(
        (texts(&f), f.missed, f.restarted),
        (vec!["again".into(), "and again".into()], 0, true)
    );
    assert_eq!(b.held_n(), Some(1));
}

/// The newest message missing, and an old ref replayed: nothing new, and
/// what's held stays.
#[test]
fn missing_and_stale() {
    let s = Server::start();
    let (_, mut a, _, mut b) = pair(&s);
    a.send(&s, "m0");
    let mut old_ref = None;
    b.fetch_via(&s, 100, |req, resp| {
        if !is_blob(req) {
            old_ref = Some(resp.clone());
        }
        resp
    });
    a.send(&s, "m1");
    let held = b.chat.members[0].held;

    // The server withholds the newest message.
    let gone = |req: &Request, resp: Response| match is_blob(req) {
        true => Response {
            status: 404,
            ..Response::default()
        },
        false => resp,
    };
    let f = b.fetch_via(&s, 100, gone);
    assert!(matches!(f.missing, Some(Missing::Newest(_))), "{f:?}");
    assert_eq!((f.messages.len(), b.chat.members[0].held), (0, held));
    assert_eq!(b.receive(&s), ["m1"]);

    // The server replays the ref naming m0: stale.
    let replay = |req: &Request, resp| match is_blob(req) {
        true => resp,
        false => old_ref.clone().unwrap(),
    };
    let held = b.chat.members[0].held;
    let f = b.fetch_via(&s, 100, replay);
    assert_eq!((f.missing, f.messages.len()), (Some(Missing::Stale), 0));
    assert_eq!(b.chat.members[0].held, held);
    a.send(&s, "m2");
    assert_eq!(b.receive(&s), ["m2"]);
}

/// Altered or forged data is bad: never used. In the ref or the target,
/// held stays; further back, the walk ends, and what was read before it
/// is handed over.
#[test]
fn bad_data() {
    let s = Server::start();
    let (alice, mut a, _, mut b) = pair(&s);
    a.send(&s, "m0");
    assert_eq!(b.receive(&s), ["m0"]);
    a.send(&s, "m1");
    let held = b.chat.members[0].held;

    // The server alters the newest message: its digest fails.
    let altered = |req: &Request, mut resp: Response| {
        if is_blob(req) {
            resp.body[50] ^= 1;
        }
        resp
    };
    let f = b.fetch_via(&s, 100, altered);
    assert_eq!(f.bad, Some(Error::Proto(proto::Error::Digest)));
    assert_eq!((f.messages.len(), b.chat.members[0].held), (0, held));
    // The server alters the ref: its signature fails.
    let forged = |req: &Request, mut resp: Response| {
        if !is_blob(req) {
            resp.body[100] ^= 1;
        }
        resp
    };
    let f = b.fetch_via(&s, 100, forged);
    assert!(f.bad.as_ref().is_some_and(Error::is_bad), "{f:?}");
    assert_eq!(b.chat.members[0].held, held);
    assert_eq!(b.receive(&s), ["m1"]);
    let held = b.chat.members[0].held;

    // Something with Alice's key (not her client) points her ref at a blob
    // that doesn't open: a bad seal.
    let cap = alice.write_cap(Seed([7; 32]));
    let op = pointer::set(
        cap.clone(),
        caps(),
        b"not a message".into(),
        s.now(),
        nonce(),
    );
    s.http.run(op).unwrap();
    let f = b.fetch(&s, 100);
    assert_eq!((f.bad, f.messages.len()), (Some(Error::Open), 0));
    // Alice's own client can't build on it either: sending is refused.
    let op = a.chat.send(caps(), "m3", s.now(), [nonce(), nonce()]);
    let e = a.http.run(op.unwrap()).unwrap_err();
    assert_eq!(e.to_string(), Error::Open.to_string());
    assert_eq!(b.chat.members[0].held, held);
    // A good message whose `prev` doesn't open: bad further back only ends
    // the walk. It is handed over and held, so it doesn't come again.
    let m = Message {
        n: 2,
        time: s.now(),
        prev: Some(ddd_core::Digest::of(b"not a message")),
        body: Body::Text(b"m2".into()),
    };
    let op = pointer::set(cap, caps(), m.seal(&a.chat.me, nonce()), s.now(), nonce());
    s.http.run(op).unwrap();
    let f = b.fetch(&s, 100);
    assert_eq!((texts(&f), f.bad), (vec!["m2".into()], Some(Error::Open)));
    assert_eq!(b.held_n(), Some(2));
    assert!(b.receive(&s).is_empty());
}

fn share(server: &Server, bytes: &[u8], k: u8) -> ReadCap {
    let cap = WriteCap {
        key: key(k),
        seed: Seed([k + 1; 32]),
    };
    server
        .http
        .run(
            read_sharing::Publish::new(cap, caps(), bytes, server.now(), [nonce(), nonce()])
                .unwrap(),
        )
        .unwrap()
}

#[test]
fn invite_reply_and_explicit_intro() {
    let s = Server::start();
    let sharing = Server::start();
    let (_, mut a, _, mut b) = pair(&s);
    let charlie = Id { key: key(3) };
    let invite = a.chat.invite(true);
    let cap = share(&sharing, &invite.to_cbor(), 31);
    let link = Link::new(
        cap,
        Some(sharing.base.clone()),
        Some("not-an-invite".into()),
    )
    .unwrap();
    let link: Link = link.to_string().parse().unwrap();
    assert_eq!(link.server(), Some(sharing.base.as_str()));
    let fetch = |server: &Server, cap| {
        server
            .http
            .run(read_sharing::Fetch::new(cap, caps(), server.now()))
            .unwrap()
    };
    assert_eq!(fetch(&s, link.cap.clone()), None); // not the chat server
    let checked = Invite::from_cbor(&fetch(&sharing, link.cap).unwrap()).unwrap();
    assert_eq!(checked.invite, invite);
    assert_eq!(checked.invite.roster, [b.chat.cert]);
    let mut c = Client::new(
        Chat::join(
            &charlie,
            &checked.invite,
            s.base.clone(),
            Some(&a.chat.cert.id),
        )
        .unwrap(),
    );
    assert_eq!(c.chat.members.len(), 1); // roster is optional, never applied here
    assert!(
        c.chat
            .fetch(&b.chat.cert.author, caps(), s.now(), 10)
            .is_none()
    );

    let bare = share(&sharing, &c.chat.cert.to_bytes(), 32).to_base64();
    let reply = fetch(&sharing, bare.parse::<Link>().unwrap().cap).unwrap();
    assert_eq!(reply.len(), 192);
    let reply = ChatCert::from_bytes(&reply).unwrap();
    assert!(a.chat.check_member(&reply).unwrap());
    assert!(a.chat.member(&reply.author).is_none());
    a.chat.accept(reply).unwrap();
    let sent = a
        .http
        .run(
            a.chat
                .send_body(caps(), Body::intro(reply), s.now(), [nonce(), nonce()])
                .unwrap(),
        )
        .unwrap();
    a.chat.record_sent(&sent);

    c.send(&s, "hello from Charlie");
    let got = b.fetch(&s, 100);
    assert_eq!(got.messages[0].body, Body::intro(reply));
    assert!(b.chat.fetch(&reply.author, caps(), s.now(), 10).is_none());
    assert_eq!(b.chat.members.len(), 1); // reading/recording never accepts
    b.chat.accept(reply).unwrap();
    let got = b
        .http
        .run(b.chat.fetch(&reply.author, caps(), s.now(), 10).unwrap())
        .unwrap();
    assert_eq!(texts(&got), ["hello from Charlie"]);
}

#[test]
fn bad_intro_at_target_and_further_back() {
    let s = Server::start();
    let (_, mut a, _, mut b) = pair(&s);
    a.send(&s, "held");
    b.receive(&s);
    let held = b.chat.members[0].held;
    let wrong = Chat::start(&Id { key: key(3) }, Seed([8; 32]), s.base.clone()).cert;
    let valid = Chat::start(&Id { key: key(3) }, a.chat.me.seed.clone(), s.base.clone()).cert;
    let mut bytes = valid.to_bytes();
    bytes[191] ^= 1;
    let bad = ChatCert::from_bytes(&bytes).unwrap();
    let put = |m: Message| {
        let sealed = m.seal(&a.chat.me, nonce());
        let digest = ddd_core::Digest::of(&sealed);
        s.http
            .run(pointer::set(
                a.chat.me.clone(),
                caps(),
                sealed,
                s.now(),
                nonce(),
            ))
            .unwrap();
        digest
    };
    let mut bad_digest = None;
    for cert in [wrong, bad] {
        bad_digest = Some(put(Message {
            n: 1,
            time: s.now(),
            prev: held.map(|h| h.digest),
            body: Body::intro(cert),
        }));
        let got = b.fetch(&s, 100);
        assert_eq!(got.bad, Some(Error::Open));
        assert!(got.messages.is_empty());
        assert_eq!(got.newest, held);
    }
    put(Message {
        n: 2,
        time: s.now(),
        prev: bad_digest,
        body: Body::Text(b"checked".into()),
    });
    let got = b.fetch(&s, 100);
    assert_eq!(got.bad, Some(Error::Open));
    assert_eq!(texts(&got), ["checked"]);
    assert_eq!(b.held_n(), Some(2));
    assert_eq!(b.chat.members.len(), 1);
}

#[test]
fn share_missing_and_bad_data() {
    let s = Server::start();
    let cap = share(&s, b"share", 39);
    let fetch = || read_sharing::Fetch::new(cap.clone(), caps(), s.now());
    let absent = || Response {
        status: 404,
        ..Response::default()
    };
    for blob in [false, true] {
        assert_eq!(
            run_via(&s.http, fetch(), |req, resp| {
                if is_blob(req) == blob { absent() } else { resp }
            }),
            Ok(None)
        );
        assert!(
            run_via(&s.http, fetch(), |req, mut resp| {
                if is_blob(req) == blob {
                    resp.body[0] ^= 1;
                }
                resp
            })
            .unwrap_err()
            .is_bad()
        );
    }
    let r = s.get_ref(&cap.key).unwrap().unwrap();
    assert_eq!(r.seq, 0);
    assert_eq!(
        s.http
            .run(read_sharing::Fetch::new(cap.clone(), caps(), r.expire_at))
            .unwrap(),
        None
    );
    // A correctly signed pointer and matching digest aren't enough: the
    // target still has to be sealed with the read cap.
    let write = WriteCap {
        key: key(40),
        seed: Seed([41; 32]),
    };
    let cap = ReadCap::from(&write);
    s.http
        .run(pointer::set(
            write,
            caps(),
            b"not sealed".into(),
            s.now(),
            nonce(),
        ))
        .unwrap();
    assert_eq!(
        run_via(
            &s.http,
            read_sharing::Fetch::new(cap, caps(), s.now()),
            |_, r| r
        ),
        Err(Error::Open)
    );
}

/// An old ref of yours replayed while sending: `n` doesn't go down.
#[test]
fn send_after_replay() {
    let s = Server::start();
    let (_, mut a, _, mut b) = pair(&s);
    a.send(&s, "m0");
    // While sending m1, keep the ref naming m0.
    let mut old_ref = None;
    let op = a.chat.send(caps(), "m1", s.now(), [nonce(), nonce()]);
    let sent = run_via(&a.http, op.unwrap(), |req, resp| {
        if req.method == Method::Get {
            old_ref = Some(resp.clone());
        }
        resp
    });
    a.chat.record_sent(&sent.unwrap());
    // Sending m2, the server first replays it: m0 is fetched, but `n` is
    // after m1's. The write then fails its precondition, and the retry
    // reads the live ref.
    let cap = ReadCap::from(&a.chat.me);
    let (mut replayed, mut ns) = (false, Vec::new());
    let op = a.chat.send(caps(), "m2", s.now(), [nonce(), nonce()]);
    let sent = run_via(&a.http, op.unwrap(), |req, resp| match req.method {
        Method::Put if req.path.starts_with("/ddd/v1/b/") => {
            ns.push(Message::open(&cap, &req.body).unwrap().n);
            resp
        }
        Method::Get if !is_blob(req) && !replayed => {
            replayed = true;
            old_ref.clone().unwrap()
        }
        _ => resp,
    });
    assert_eq!((sent.unwrap().message.n, ns), (2, vec![2, 2]));
    assert_eq!(b.receive(&s), ["m0", "m1", "m2"]);
}

/// Two devices of one identity: each learns the other's last message from
/// the ref, also when they race.
#[test]
fn two_devices() {
    let s = Server::start();
    let (alice, mut a, _, mut b) = pair(&s);
    let mut a2 =
        Client::new(Chat::join(&alice, &b.chat.invite(false), s.base.clone(), None).unwrap());
    assert_eq!(a2.chat.me.author(), a.chat.me.author());
    assert_eq!(a.send(&s, "laptop"), 0);
    assert_eq!(a2.send(&s, "phone"), 1);
    assert_eq!(a.send(&s, "laptop again"), 2);
    assert_eq!(b.receive(&s), ["laptop", "phone", "laptop again"]);

    // The laptop reads the ref, then the phone sends: the laptop's write
    // fails its precondition, and it starts again from the ref.
    let op = a.chat.send(caps(), "raced", s.now(), [nonce(), nonce()]);
    let op = step(&a.http, op.unwrap());
    assert_eq!(a2.send(&s, "first"), 3);
    let sent = a.http.run(op).unwrap();
    assert_eq!(sent.message.n, 4);
    assert_eq!(b.receive(&s), ["first", "raced"]);
}
