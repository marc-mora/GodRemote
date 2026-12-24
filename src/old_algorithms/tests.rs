use super::*;
use crate::i18n::{Lang, translate};

/// Lo de un switch que se quedó en 2008.
const OLD: Lists = Lists {
    exchange: "diffie-hellman-group1-sha1",
    host_key: "ssh-rsa",
    cipher: "3des-cbc,aes128-cbc",
    mac: ["hmac-md5,hmac-sha1"; 2],
};

/// Lo de un servidor de ahora, que todavía admite alguno viejo.
const MODERN: Lists = Lists {
    exchange: "curve25519-sha256,ext-info-s,diffie-hellman-group14-sha1,kex-strict-s-v00@openssh.com",
    host_key: "ssh-ed25519,ssh-rsa",
    cipher: "aes256-gcm@openssh.com,aes128-cbc",
    mac: ["hmac-sha2-256,hmac-sha1"; 2],
};

#[derive(Clone, Copy)]
struct Lists {
    exchange: &'static str,
    host_key: &'static str,
    cipher: &'static str,
    mac: [&'static str; 2],
}

impl Lists {
    /// Lo que manda ese servidor al conectar.
    fn sent(self) -> Vec<u8> {
        let mut message = vec![KEXINIT];
        message.extend([7; 16]);
        let [to_server, from_server] = self.mac;
        for names in [
            self.exchange,
            self.host_key,
            self.cipher,
            "el-de-vuelta-no-se-mira",
            to_server,
            from_server,
            "none",
            "none",
            "",
            "",
        ] {
            message.extend(u32::try_from(names.len()).unwrap().to_be_bytes());
            message.extend(names.as_bytes());
        }
        message.extend([0; 5]);
        [b"SSH-2.0-Viejo_1.0\r\n".to_vec(), packet(&message)].concat()
    }

    fn offer(self) -> Offer {
        Offer::parse(&self.sent()).unwrap()
    }

    /// Lo que se le cuenta a quien conecta con él.
    fn refused(self, session: &Session, available: bool) -> Option<Refused> {
        Refused::new(session, &self.offer(), &Preferred::DEFAULT, available)
    }

    fn remedy(self) -> Option<Remedy> {
        self.refused(&Session::default(), true).map(|r| r.remedy)
    }
}

fn packet(message: &[u8]) -> Vec<u8> {
    const PADDING: u8 = 6;
    let length = 1 + message.len() + usize::from(PADDING);
    let mut packet = u32::try_from(length).unwrap().to_be_bytes().to_vec();
    packet.push(PADDING);
    packet.extend(message);
    packet.extend([0; PADDING as usize]);
    packet
}

fn permitted() -> Session {
    Session {
        old_algorithms: Some(true),
        ..Session::default()
    }
}

fn names<N: AsRef<str>>(list: &[N]) -> Vec<&str> {
    list.iter().map(AsRef::as_ref).collect()
}

#[test]
fn what_a_server_offers_is_read_from_its_greeting() {
    let offer = MODERN.offer();
    // (Sin las señales, que no son algoritmos.)
    assert_eq!(
        offer.exchange,
        ["curve25519-sha256", "diffie-hellman-group14-sha1"]
    );
    assert_eq!(offer.host_key, ["ssh-ed25519", "ssh-rsa"]);
    assert_eq!(offer.cipher, ["aes256-gcm@openssh.com", "aes128-cbc"]);
    assert_eq!(offer.mac[0], ["hmac-sha2-256", "hmac-sha1"]);
    assert_eq!(offer.mac[1], offer.mac[0]);

    // Antes de presentarse puede mandar otras líneas, y antes de la lista,
    // otros mensajes.
    let sent = MODERN.sent();
    let (version, list) = sent.split_at(b"SSH-2.0-Viejo_1.0\r\n".len());
    let sent = [&b"Aviso legal\r\n"[..], version, &packet(&[2, 0, 0]), list].concat();
    assert_eq!(Offer::parse(&sent), Some(offer));
}

/// Lo manda cualquiera que escuche en ese puerto.
#[test]
fn a_broken_greeting_says_nothing_and_breaks_nothing() {
    let sent = OLD.sent();
    let whole = OLD.offer();
    // Cortado por donde sea.
    let read: Vec<Offer> = (0..sent.len())
        .filter_map(|end| Offer::parse(&sent[..end]))
        .collect();
    assert_eq!(read, []);
    assert_eq!(Offer::parse(&sent), Some(whole));

    // Cada byte cambiado por el mayor (largos imposibles, más relleno que
    // paquete, otro mensaje…): se entienda o no, no se cae.
    for at in 0..sent.len() {
        let mut broken = sent.clone();
        broken[at] = 0xff;
        let _ = Offer::parse(&broken);
    }
    for sent in [
        &b""[..],
        b"SSH-2.0-x",
        b"SSH-2.0-x\r\n",
        b"HTTP/1.1 400 Bad Request\r\n\r\n",
        b"SSH-2.0-x\r\n\0\0\0\0",
        b"SSH-2.0-x\r\n\0\0\0\x01\x00",
        b"SSH-2.0-x\r\n\0\0\0\x02\x01\x14",
    ] {
        assert_eq!(Offer::parse(sent), None, "{sent:?}");
    }

    // Lo que no puede ser el nombre de un algoritmo no llega al mensaje.
    let long = "x".repeat(LONGEST_NAME + 1);
    let cipher: &'static str = format!("aes128-cbc,\u{1b}[31mrojo,,con espacio,{long}").leak();
    let offer = Lists { cipher, ..OLD }.offer();
    assert_eq!(offer.cipher, ["aes128-cbc"]);
}

#[test]
fn the_old_ones_go_after_the_usual_ones() {
    let usual = client::Config::default();
    let mut config = client::Config::default();
    extend(&mut config);
    for (now, before, added) in [
        (
            names(&config.preferred.kex),
            names(&usual.preferred.kex),
            &KEX[..],
        ),
        (
            names(&config.preferred.cipher),
            names(&usual.preferred.cipher),
            &CIPHERS[..],
        ),
        (
            names(&config.preferred.mac),
            names(&usual.preferred.mac),
            &MACS[..],
        ),
    ] {
        let (first, last) = now.split_at(before.len());
        assert_eq!(first, before);
        assert!(
            added.iter().all(|name| !before.contains(name)),
            "{before:?}"
        );
        // La reforzada no compila todos (y allí no se añaden).
        if HAS_OLD_ALGORITHMS {
            assert_eq!(last, added);
        }
    }
    // De la clave no se toca nada: `ssh-rsa` ya está, la última.
    let keys: Vec<&str> = config.preferred.key.iter().map(|k| k.as_str()).collect();
    assert_eq!(keys.last(), Some(&"ssh-rsa"));
    assert_eq!(config.preferred.key, usual.preferred.key);
}

#[test]
fn only_a_host_with_permission_gets_them() {
    let offered = |session: &Session| {
        let mut config = client::Config::default();
        apply(session, &mut config);
        names(&config.preferred.kex).join(",")
    };
    let usual = names(&Preferred::DEFAULT.kex).join(",");
    assert_eq!(offered(&Session::default()), usual);
    let denied = Session {
        old_algorithms: Some(false),
        ..Session::default()
    };
    assert_eq!(offered(&denied), usual);
    // En la reforzada, ni con él.
    assert_eq!(offered(&permitted()) != usual, HAS_OLD_ALGORITHMS);
}

#[test]
fn a_refusal_says_what_the_server_offers_and_whether_allowing_them_helps() {
    let host = Session {
        name: "sw-planta-2".into(),
        ..Session::default()
    };
    let refused = OLD.refused(&host, true).unwrap();
    assert_eq!(refused.host, host.id);
    assert_eq!(refused.name, "sw-planta-2");
    assert_eq!(refused.remedy, Remedy::Allow);
    // La clave no se nombra: en `ssh-rsa` sí coinciden.
    assert_eq!(
        refused.offers(),
        "Ofrece: intercambio de claves (diffie-hellman-group1-sha1); cifrado (3des-cbc, \
         aes128-cbc); integridad (hmac-md5, hmac-sha1)."
    );
    let text = refused.to_string();
    assert!(
        text.contains("«Permitir algoritmos SSH antiguos»"),
        "{text}"
    );
    assert!(text.ends_with(&refused.offers()), "{text}");

    // Si hay algo en común, el fallo es otro.
    assert_eq!(MODERN.remedy(), None);

    // Una lista larga se recorta.
    let cipher = "a1-cbc,a2-cbc,a3-cbc,a4-cbc,a5-cbc,a6-cbc,a7-cbc,a8-cbc,a9-cbc,aes128-cbc";
    let refused = Lists { cipher, ..MODERN }.refused(&host, true).unwrap();
    assert_eq!(refused.remedy, Remedy::Allow);
    assert_eq!(
        refused.offers(),
        "Ofrece: cifrado (a1-cbc, a2-cbc, a3-cbc, a4-cbc, a5-cbc, a6-cbc, a7-cbc, a8-cbc…)."
    );
}

/// El botón solo sale si de verdad lo arregla.
#[test]
fn nothing_is_promised_that_would_not_work() {
    for hopeless in [
        // Una clave DSA, un cifrado o una integridad que russh no tiene.
        Lists {
            host_key: "ssh-dss",
            ..OLD
        },
        Lists {
            cipher: "arcfour,blowfish-cbc",
            ..OLD
        },
        Lists {
            mac: ["hmac-md5"; 2],
            ..OLD
        },
        // …aunque sea solo en un sentido.
        Lists {
            mac: ["hmac-sha1", "hmac-md5"],
            ..OLD
        },
        Lists {
            exchange: "",
            ..OLD
        },
    ] {
        assert_eq!(hopeless.remedy(), Some(Remedy::Nothing));
    }
    let refused = Lists {
        host_key: "ssh-dss",
        ..MODERN
    }
    .refused(&Session::default(), true)
    .unwrap();
    assert_eq!(refused.offers(), "Ofrece: clave del servidor (ssh-dss).");
}

#[test]
fn the_integrity_does_not_matter_if_the_cipher_brings_its_own() {
    let mac = ["hmac-md5"; 2];
    assert_eq!(Lists { mac, ..MODERN }.remedy(), None);
    // (Con otro cifrado sí.)
    let cipher = "aes256-ctr";
    let lists = Lists {
        cipher,
        mac,
        ..MODERN
    };
    assert_eq!(lists.remedy(), Some(Remedy::Nothing));
    let mac = ["hmac-sha1"; 2];
    let lists = Lists {
        cipher,
        mac,
        ..MODERN
    };
    assert_eq!(lists.remedy(), Some(Remedy::Allow));
}

#[test]
fn the_hardened_edition_says_that_it_does_not_have_them() {
    for (session, allowed) in [(Session::default(), false), (permitted(), true)] {
        let refused = OLD.refused(&session, false).unwrap();
        assert_eq!(refused.remedy, Remedy::OtherEdition { allowed });
        let text = refused.to_string();
        assert!(text.contains("«SSH reforzada» no los lleva"), "{text}");
        assert!(text.contains("edición completa"), "{text}");
    }
    // Lo que tampoco arreglaría la otra no la recomienda.
    let refused = Lists {
        host_key: "ssh-dss",
        ..OLD
    }
    .refused(&permitted(), false)
    .unwrap();
    assert_eq!(refused.remedy, Remedy::Nothing);
}

/// Quien solo recibe el texto decide por sus palabras (véase
/// `ssh::worth_retrying`): repetirlo no lo arregla, esté en el idioma que esté.
/// Y donde se recorta (a 300 caracteres, contando lo que se le ponga delante),
/// cabe entero lo que hay que hacer.
#[test]
fn nobody_insists_and_the_advice_is_not_cut() {
    for remedy in [
        Remedy::Allow,
        Remedy::OtherEdition { allowed: false },
        Remedy::OtherEdition { allowed: true },
        Remedy::Nothing,
    ] {
        let mut refused = OLD.refused(&Session::default(), true).unwrap();
        refused.remedy = remedy;
        let (problem, advice) = refused.explain();
        for lang in [Lang::Es, Lang::En] {
            let text = format!("{} {}", translate(lang, problem), translate(lang, advice));
            assert!(!crate::ssh::worth_retrying(&text), "{text}");
            assert!(text.chars().count() < 230, "{text}");
        }
    }
}

#[test]
fn a_greeting_is_kept_only_while_it_matters() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    rt.block_on(async {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (mut server, client) = tokio::io::duplex(1 << 20);
        let greeting = Greeting::default();
        let mut stream = greeting.listen(client);

        // Lo que llega se lee igual, y en el otro sentido pasa todo.
        let sent = OLD.sent();
        server.write_all(&sent).await.unwrap();
        let mut read = vec![0; sent.len()];
        stream.read_exact(&mut read).await.unwrap();
        assert_eq!(read, sent);
        stream.write_all(b"hola").await.unwrap();
        let mut read = [0; 4];
        server.read_exact(&mut read).await.unwrap();
        assert_eq!(&read, b"hola");

        // No crece sin límite.
        let much = vec![b'x'; 2 * KEPT];
        server.write_all(&much).await.unwrap();
        let mut read = vec![0; much.len()];
        stream.read_exact(&mut read).await.unwrap();
        assert_eq!(lock(&greeting.0).len(), KEPT);

        // Y al terminar el saludo ya no se guarda nada.
        let error = greeting.explain(
            anyhow::anyhow!("No common algorithm"),
            &Session::default(),
            &Preferred::DEFAULT,
        );
        assert!(refused(&error).is_some(), "{error}");
        assert!(stream.received.upgrade().is_none());
        server.write_all(b"sigue").await.unwrap();
        let mut read = [0; 5];
        stream.read_exact(&mut read).await.unwrap();
        assert_eq!(&read, b"sigue");
    });

    // Un fallo que no es por esto se deja como estaba.
    let error = Greeting::default().explain(
        anyhow::anyhow!("Connection reset by peer"),
        &Session::default(),
        &Preferred::DEFAULT,
    );
    assert_eq!(error.to_string(), "Connection reset by peer");
}

fn agreed(cipher: &str, mac: &str) -> Agreed {
    Agreed {
        exchange: "curve25519-sha256".into(),
        host_key: "ssh-ed25519".into(),
        cipher: cipher.into(),
        mac: [mac.into(), mac.into()],
    }
}

#[test]
fn a_connection_that_uses_one_leaves_a_note() {
    let notes = Notes::default();
    let hop = Session {
        name: "salto".into(),
        ..permitted()
    };
    let host = permitted();
    // Por orden: los saltos y el destino.
    notes.greeted(&hop, Some(agreed("aes128-cbc", "hmac-sha2-256")));
    notes.greeted(&host, Some(agreed("aes256-ctr", "hmac-sha1")));
    let used = notes.used();
    if !HAS_OLD_ALGORITHMS {
        // Lo que la reforzada no enseña a permitir, tampoco lo señala.
        assert_eq!(used, []);
        return;
    }
    assert_eq!(used.len(), 2);
    assert_eq!((used[0].host, used[0].name.as_str()), (hop.id, "salto"));
    assert_eq!(used[1].host, host.id);
    assert_eq!(
        used[1].agreed.algorithms(),
        [
            (What::Exchange, "curve25519-sha256"),
            (What::HostKey, "ssh-ed25519"),
            (What::Cipher, "aes256-ctr"),
            (What::Mac, "hmac-sha1"),
        ]
    );
    // Otro saludo con el mismo equipo sustituye al anterior.
    notes.greeted(&host, Some(agreed("aes256-ctr", "hmac-sha2-256")));
    assert_eq!(notes.used().len(), 1);

    // Lo que no se usa no cuenta: la integridad de un cifrado que ya la trae.
    notes.greeted(&host, Some(agreed("aes256-gcm@openssh.com", "hmac-sha1")));
    assert_eq!(notes.used().len(), 1);
    // Ni lo que se negocia sin haber permitido nada (la clave `ssh-rsa`).
    let mut rsa = agreed("aes256-ctr", "hmac-sha2-256");
    rsa.host_key = "ssh-rsa".into();
    notes.greeted(&Session::default(), Some(rsa.clone()));
    assert_eq!(notes.used().len(), 1);
    notes.greeted(&host, Some(rsa));
    assert_eq!(notes.used().len(), 2);
}

/// Lo que se sale de lo que se ofrece siempre, aunque no se use o no sea de lo
/// que ya no es seguro.
#[test]
fn it_is_known_whether_the_permission_was_needed() {
    let needed = |agreed: Agreed| {
        let (notes, host) = (Notes::default(), permitted());
        notes.greeted(&host, Some(agreed));
        notes.needed_by(host.id)
    };
    let modern = agreed("aes256-ctr", "hmac-sha2-256");
    let mut curve = modern.clone();
    curve.exchange = "ecdh-sha2-nistp256".into();
    assert!(needed(curve));
    assert!(needed(agreed("aes128-cbc", "hmac-sha2-256")));
    assert!(needed(agreed("aes256-ctr", "hmac-sha1")));
    assert!(needed(agreed("aes256-gcm@openssh.com", "hmac-sha1")));
    // La clave `ssh-rsa` se ofrece siempre.
    let mut rsa = modern.clone();
    rsa.host_key = "ssh-rsa".into();
    assert!(!needed(rsa));
    assert!(!needed(modern));
}

#[test]
fn a_connection_that_could_not_be_made_says_with_which_host() {
    let notes = Notes::default();
    let hop = Session::default();
    notes.failed(&anyhow::anyhow!("Connection refused"));
    assert_eq!(notes.refused(), None);

    // Aunque el error venga envuelto en lo que se le añade por el camino.
    let error = anyhow::Error::from(OLD.refused(&hop, true).unwrap()).context("en el salto web");
    notes.failed(&error);
    assert_eq!(notes.refused().map(|r| r.host), Some(hop.id));
    // Todas las copias son la misma nota.
    assert!(notes.clone().refused().is_some());

    // Y si acaba conectando, ya no hay nada que ofrecer.
    notes.greeted(&hop, None);
    assert_eq!(notes.refused(), None);
}

#[test]
fn the_old_ones_are_marked_as_such() {
    for old in KEX[3..].iter().chain(&CIPHERS).chain(&MACS) {
        assert_eq!(label(old), format!("{old} (antiguo)"));
    }
    // Las curvas del NIST van con ellos, pero no son de los malos. Ni nada de
    // lo de siempre, quitando `ssh-rsa`.
    let usual = Preferred::DEFAULT;
    let usual = names(&usual.kex)
        .into_iter()
        .chain(names(&usual.cipher))
        .chain(names(&usual.mac))
        .chain(usual.key.iter().map(|key| key.as_str()))
        .map(str::to_string)
        .collect::<Vec<_>>();
    for name in KEX[..3].iter().map(|name| name.to_string()).chain(usual) {
        assert_eq!(is_old(&name), name == "ssh-rsa", "{name}");
    }
}
