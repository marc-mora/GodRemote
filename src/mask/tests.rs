use super::*;
use crate::model::{Folder, Node, Protocol, Session};

fn host(name: &str, address: &str, user: &str) -> Session {
    Session {
        name: name.into(),
        host: address.into(),
        username: user.into(),
        port: 22,
        protocol: Protocol::Ssh,
        ..Default::default()
    }
}

#[test]
fn nothing_is_hidden_while_the_mode_is_off() {
    plain_mode(|| {
        assert!(!on());
        assert_eq!(host_of("web-01"), "web-01");
        assert_eq!(names("web-01 · 10.0.0.5"), "web-01 · 10.0.0.5");
        assert_eq!(
            message("No se pudo conectar a 10.0.0.5"),
            "No se pudo conectar a 10.0.0.5"
        );
        assert_eq!(target("ana@10.0.0.5:22"), "ana@10.0.0.5:22");
        // Las marcas de los datos variables sí se quitan.
        let marked = format!("a {OPEN}b{CLOSE} c");
        assert_eq!(message(&marked), "a b c");
    });
}

/// Las pruebas van varias a la vez: la que pone el modo no tapa los nombres
/// de las demás.
#[test]
fn each_test_has_its_own_mode() {
    presenting(|| {
        assert!(on());
        assert!(!std::thread::spawn(on).join().unwrap());
    });
    assert!(!on());
}

/// (Pequeño ayudante: `host` es el nombre de la función de arriba.)
fn host_of(value: &str) -> String {
    super::host(value).into_owned()
}

#[test]
fn each_name_gets_its_own_placeholder_and_keeps_it() {
    presenting(|| {
        let tree = Tree {
            nodes: vec![
                Node::Session(host("Web de producción", "10.0.0.5", "ana")),
                Node::Folder(Folder {
                    id: uuid::Uuid::new_v4(),
                    name: "Clientes".into(),
                    defaults: Default::default(),
                    inventory: None,
                    children: vec![Node::Session(host("", "db.interno.ejemplo", "root"))],
                }),
            ],
        };
        learn_tree(&tree);
        let web = host_of("Web de producción");
        let db = host_of("db.interno.ejemplo");
        // Ni el nombre de verdad ni nada que se le parezca.
        assert_ne!(web, "Web de producción");
        assert_ne!(db, "db.interno.ejemplo");
        // Dos equipos distintos, dos marcadores distintos.
        assert_ne!(web, db);
        // Y siempre el mismo para el mismo equipo, también si se quita el
        // modo y se vuelve a poner.
        assert_eq!(host_of("Web de producción"), web);
        set(false);
        set(true);
        assert_eq!(host_of("Web de producción"), web);
        // El usuario y la carpeta, igual, y cada uno con lo suyo.
        let user1 = user("ana").into_owned();
        let user2 = user("root").into_owned();
        assert_ne!(user1, "ana");
        assert_ne!(user1, user2);
        assert_eq!(user("ana"), user1);
        assert_ne!(folder("Clientes"), "Clientes");
        // El nombre de un equipo no distingue mayúsculas.
        assert_eq!(host_of("WEB DE PRODUCCIÓN"), web);
    });
}

#[test]
fn a_hidden_address_still_looks_like_an_address() {
    presenting(|| {
        let v4 = host_of("192.168.7.31");
        let v6 = host_of("2001:db8::1");
        assert!(parse_ip(&v4).is_some_and(|ip| ip.is_ipv4()), "{v4}");
        assert!(parse_ip(&v6).is_some_and(|ip| ip.is_ipv6()), "{v6}");
        assert_ne!(v4, "192.168.7.31");
        assert_ne!(v6, "2001:db8::1");
        // Las de esta máquina no se tapan: no dicen quién es nadie.
        assert_eq!(host_of("127.0.0.1"), "127.0.0.1");
        assert_eq!(host_of("::1"), "::1");
        assert_eq!(host_of("localhost"), "localhost");
        let described = names("-L 127.0.0.1:8080 hacia 10.3.2.1:80");
        assert!(
            described.starts_with("-L 127.0.0.1:8080 hacia "),
            "{described}"
        );
        assert!(!described.contains("10.3.2.1"), "{described}");
        assert!(described.ends_with(":80"), "{described}");
    });
}

#[test]
fn a_host_and_its_address_share_their_number() {
    presenting(|| {
        let tree = Tree {
            nodes: vec![Node::Session(host("Correo", "10.9.9.9", "ana"))],
        };
        learn_tree(&tree);
        let name = host_of("Correo");
        let address = host_of("10.9.9.9");
        // «equipo-7» conecta a «10.0.0.7»: el mismo número en los dos.
        let last = |text: &str| -> String {
            text.chars()
                .rev()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .chars()
                .rev()
                .collect()
        };
        assert!(!last(&name).is_empty(), "{name}");
        assert_eq!(last(&name), last(&address), "{name} / {address}");
    });
}

#[test]
fn free_text_hides_addresses_and_names_that_are_not_words() {
    presenting(|| {
        let tree = Tree {
            nodes: vec![Node::Session(host("web-01", "10.0.0.5", "ana"))],
        };
        learn_tree(&tree);
        // En una frase se tapan las direcciones y los nombres que no se
        // confunden con una palabra.
        let notice = message("No se pudo conectar a web-01 (10.0.0.5): tiempo agotado");
        assert!(!notice.contains("web-01"), "{notice}");
        assert!(!notice.contains("10.0.0.5"), "{notice}");
        assert!(notice.contains("tiempo agotado"), "{notice}");
        // Un nombre marcado como dato variable se tapa aunque sea una
        // palabra cualquiera (es lo que hace el informe de diagnóstico).
        let tree = Tree {
            nodes: vec![Node::Session(host("Oficina", "10.0.0.6", "ana"))],
        };
        learn_tree(&tree);
        let text = format!("Equipo: {OPEN}Oficina{CLOSE}");
        let marked = message(&text);
        assert!(!marked.contains("Oficina"), "{marked}");
        // Y en un texto de nombres (un título, una fila) se tapa todo lo
        // conocido.
        let title = names("nginx.conf · Oficina");
        assert!(!title.contains("Oficina"), "{title}");
        assert!(title.contains("nginx.conf"), "{title}");
    });
}

#[test]
fn a_target_keeps_its_shape_and_its_port() {
    presenting(|| {
        let masked = target("ana@10.0.0.5:2222");
        assert!(masked.ends_with(":2222"), "{masked}");
        assert!(masked.contains('@'), "{masked}");
        assert!(!masked.contains("ana"), "{masked}");
        assert!(!masked.contains("10.0.0.5"), "{masked}");
        // El usuario y el equipo son los mismos marcadores que en el árbol.
        let ana = user("ana").into_owned();
        assert!(masked.starts_with(&ana), "{masked}");
        // Sin usuario y sin puerto.
        assert_eq!(target("10.0.0.5"), host_of("10.0.0.5"));
        // Un dispositivo serie (que no es un destino) se deja legible.
        let serial = target("/dev/ttyUSB0 · 115200 baudios");
        assert!(serial.contains("115200 baudios"), "{serial}");
    });
}

#[test]
fn a_name_that_already_looks_hidden_does_not_get_confused() {
    presenting(|| {
        let tree = Tree {
            nodes: vec![
                Node::Session(host("equipo-1", "10.0.0.1", "usuario-1")),
                Node::Session(host("web", "10.0.0.2", "ana")),
            ],
        };
        learn_tree(&tree);
        let first = host_of("equipo-1");
        let second = host_of("web");
        // Cada uno sigue teniendo su marcador, y no el del otro.
        assert_ne!(first, second);
        assert_ne!(user("usuario-1"), user("ana"));
        // Un texto con los dos no deja ninguno sin tapar ni repetido.
        let row = names("equipo-1 · web");
        assert_eq!(row, format!("{first} · {second}"));
    });
}

#[test]
fn what_is_connected_copied_and_saved_keeps_the_real_data() {
    presenting(|| {
        let session = host("Web de producción", "10.0.0.5", "ana");
        let tree = Tree {
            nodes: vec![Node::Session(session.clone())],
        };
        learn_tree(&tree);
        // Lo más importante: conectar usa siempre el dato de verdad. Ni el
        // modelo ni lo que se le pregunta cambian con el modo puesto.
        assert_eq!(session.host, "10.0.0.5");
        assert_eq!(session.username, "ana");
        assert_eq!(session.display_name(), "Web de producción");
        assert_eq!(session.target(), "ana@10.0.0.5:22");
        assert_eq!(tree.session(session.id).unwrap().host, "10.0.0.5");
        // La orden ssh que se copia al portapapeles, con los datos buenos.
        let command = crate::ui::util::ssh_command(&session, &tree).unwrap();
        assert!(command.text.contains("10.0.0.5"), "{}", command.text);
        assert!(command.text.contains("ana@"), "{}", command.text);
        // El registro de la sesión también se nombra con el dato de verdad.
        assert!(session.target().contains("10.0.0.5"));
    });
}

#[test]
fn the_report_and_the_screen_name_things_their_own_way() {
    // En el informe, que es texto, una dirección es «ip-1»; en la pantalla
    // se tapa con otra dirección, para no descuadrar la interfaz.
    let mut report = Names::new(Naming::Report);
    assert_eq!(report.marker(Kind::Host, "web-01"), "equipo-1");
    assert_eq!(report.marker(Kind::Ip, "10.0.0.5"), "ip-1");
    assert_eq!(report.marker(Kind::User, "ana"), "usuario-1");
    assert_eq!(report.marker(Kind::Folder, "Clientes"), "carpeta-1");
    assert_eq!(report.marker(Kind::Path, "/home/ana"), "ruta-1");
    // El mismo valor, el mismo marcador; otro, otro.
    assert_eq!(report.marker(Kind::Ip, "10.0.0.5"), "ip-1");
    assert_eq!(report.marker(Kind::Ip, "10.0.0.6"), "ip-2");
    let mut screen = Names::new(Naming::Screen);
    assert_eq!(screen.marker(Kind::Host, "web-01"), "equipo-1");
    assert_eq!(screen.marker(Kind::Ip, "10.0.0.5"), "10.0.0.1");
    assert_eq!(screen.marker(Kind::Ip, "2001:db8::1"), "fd00::2");
    // Un número dado a mano (el del equipo al que pertenece la dirección).
    assert_eq!(screen.numbered(Kind::Ip, "10.0.0.7", 9), "10.0.0.9");
}

#[test]
fn known_values_are_recognized_whole() {
    let mut known = Known::default();
    assert!(known.add(Kind::Host, "web"));
    assert!(known.add(Kind::Host, "web.ejemplo.com"));
    // Repetido: no se añade dos veces.
    assert!(!known.add(Kind::Host, "web"));
    // Vacío: nada.
    assert!(!known.add(Kind::Host, "   "));
    // Un nombre que es una dirección pasa a ser dirección.
    known.add(Kind::Host, "10.0.0.5");
    assert_eq!(known.kind_of("10.0.0.5"), Some(Kind::Ip));
    assert_eq!(known.kind_of("WEB"), Some(Kind::Host));
    assert_eq!(known.kind_of("otro"), None);
    // El más largo primero: «web.ejemplo.com» no se reconoce como «web».
    let text = "web.ejemplo.com";
    assert_eq!(known.at("", text, false), Some((text.len(), Kind::Host)));
    // Y dentro de una palabra, no.
    assert_eq!(known.at("sub", "weblog", false), None);
    assert_eq!(known.at("", "weblog", false), None);
}

/// Un árbol con una carpeta por cada nombre, sin equipos.
fn folders(names: &[&str]) -> Tree {
    Tree {
        nodes: names
            .iter()
            .map(|name| {
                Node::Folder(Folder {
                    id: uuid::Uuid::new_v4(),
                    name: name.to_string(),
                    defaults: Default::default(),
                    inventory: None,
                    children: vec![],
                })
            })
            .collect(),
    }
}

/// «GRANADA» y «Granada» son dos carpetas; que una ya se conozca no puede
/// dejar a la otra a la vista.
#[test]
fn two_names_that_only_differ_in_case_are_both_hidden() {
    presenting(|| {
        learn_tree(&folders(&["GRANADA", "Granada", "CORUÑA", "Coruña"]));
        learn_session(&host("", "10.4.4.4", "Lucía"));
        learn_session(&host("", "10.4.4.5", "LUCÍA"));
        let row = names("Granada / GRANADA / Coruña / CORUÑA / Lucía / LUCÍA");
        assert!(!row.to_lowercase().contains("granada"), "{row}");
        assert!(!row.to_lowercase().contains("coruña"), "{row}");
        assert!(!row.to_lowercase().contains("lucía"), "{row}");
        // Dos carpetas, dos marcadores, y los mismos que en el árbol.
        let (big, small) = (folder("GRANADA").into_owned(), folder("Granada"));
        assert_ne!(big, small);
        assert_eq!(names("Granada / GRANADA"), format!("{small} / {big}"));
        // Y escrito de otra forma, tampoco se ve.
        assert!(!names("granada").contains("granada"));
        assert!(!names("lucía · ficheros").contains("lucía"));
    });
}

/// El nombre de un equipo y el de una carpeta pueden coincidir: el marcador
/// no puede depender de por dónde se empiece a mirar.
#[test]
fn a_folder_with_the_name_of_a_host_does_not_change_its_placeholder() {
    presenting(|| {
        learn_session(&host("Teruel", "10.4.5.1", ""));
        let before = host_of("Teruel");
        learn_tree(&folders(&["Teruel"]));
        assert_eq!(host_of("Teruel"), before);
        assert_eq!(names("Teruel · ficheros"), format!("{before} · ficheros"));
    });
}

/// En inglés los nombres van entre “…” (o "…"), no entre «…».
#[test]
fn a_quoted_name_is_hidden_in_both_languages() {
    presenting(|| {
        learn_tree(&folders(&["Albacete"]));
        learn_session(&host("Badajoz", "10.4.6.1", ""));
        for text in [
            "No se pudo abrir «albacete»",
            "Could not open “albacete”",
            "Could not open \"albacete\"",
            "“the folder albacete” is not there",
            "\"badajoz\": connection lost",
        ] {
            let hidden = message(text);
            assert!(!hidden.contains("albacete"), "{hidden}");
            assert!(!hidden.contains("badajoz"), "{hidden}");
        }
        // Cerradas las comillas, lo de después vuelve a ser texto.
        let after = message("“albacete” y albacete");
        assert!(after.ends_with(" y albacete"), "{after}");
    });
}

/// Los avisos y los errores nombran al equipo y al usuario sin comillas
/// («No se pudo conectar a oficina:22»).
#[test]
fn a_sentence_does_not_leave_a_name_in_sight() {
    presenting(|| {
        learn_session(&host("Zamora", "palencia", "matilde"));
        for text in [
            "No se pudo conectar a palencia:22: conexión rechazada",
            "No se ha podido entrar en palencia como matilde: no",
            "Contraseña para matilde@palencia:22",
            "en el salto Zamora: tiempo agotado",
            "Autenticando como matilde…",
            "Conectando a ZAMORA:22…",
        ] {
            let hidden = message(text).to_lowercase();
            for name in ["zamora", "palencia", "matilde"] {
                assert!(!hidden.contains(name), "{hidden}");
            }
        }
        // Una palabra del texto que se escribe igual salvo por la mayúscula
        // se queda.
        let sentence = "La provincia de zamora no responde";
        assert_eq!(message(sentence), sentence);
    });
}

/// Con miles de equipos se tapan miles de textos en cada fotograma, y en el
/// siguiente tienen que seguir ahí.
#[test]
fn thousands_of_names_are_worked_out_only_once() {
    let empty = || Screen {
        known: Known::default(),
        names: Names::new(Naming::Screen),
        cache: HashMap::new(),
        lang: crate::i18n::current(),
    };
    let mut screen = empty();
    let texts: Vec<String> = (0..MAX_CACHE + 500)
        .map(|n| format!("{}-{n}", n % 10))
        .collect();
    for text in &texts {
        screen.learn(Kind::Host, text);
    }
    let shown: Vec<String> = texts
        .iter()
        .map(|text| screen.apply(text, Care::Names))
        .collect();
    for (text, shown) in texts.iter().zip(&shown) {
        let kept = screen.cache.get(&(Care::Names, text.clone()));
        assert_eq!(kept, Some(shown), "{text}");
        assert_eq!(screen.apply(text, Care::Names), *shown);
    }
    // Lo que va cambiando (un aviso con una cuenta atrás…) no se guarda sin fin.
    let mut screen = empty();
    for n in 0..MAX_CACHE + 500 {
        screen.apply(&n.to_string(), Care::Phrase);
    }
    assert!(screen.cache.len() <= MAX_CACHE);
}

/// Uno muy corto se tapa donde se ve que es un nombre, y no se come las
/// palabras del texto.
#[test]
fn a_very_short_name_is_hidden_where_it_stands_alone() {
    presenting(|| {
        learn_tree(&folders(&["QZ"]));
        learn_session(&host("qx", "10.4.7.1", "qj"));
        for text in [
            "QZ / Correo",
            "Correo / QZ / Copias",
            "qx · ficheros",
            "qx (2)",
            "nginx.conf · qx",
            "qj@qx:22",
            "Carpeta QZ del cliente",
        ] {
            let hidden = names(text);
            for name in ["QZ", "qx", "qj"] {
                assert!(!hidden.contains(name), "{hidden}");
            }
        }
        assert_eq!(names("abrir qx ahora"), "abrir qx ahora");
        assert_eq!(names("qxs · qxx"), "qxs · qxx");
    });
}

/// Una orden del historial o un enlace pueden nombrar a un equipo que no
/// está en el árbol: se reconoce por la forma del destino.
#[test]
fn a_foreign_text_hides_the_hosts_it_names_too() {
    presenting(|| {
        learn_session(&host("", "10.4.8.1", "eladia"));
        for (text, kept) in [
            ("ssh eladia@pozuelo.lan", "ssh "),
            ("scp a.txt remedios@pozuelo:/srv/datos", ":/srv/datos"),
            (
                "curl https://pozuelo.lan:8443/estado?a=1",
                ":8443/estado?a=1",
            ),
            ("curl https://remedios:clave@pozuelo.lan/x", "/x"),
            ("ftp://remedios@[2001:db8::7]:21/", ":21/"),
            ("mailto:remedios@pozuelo.lan", "mailto:"),
        ] {
            let hidden = foreign(text);
            for name in ["eladia", "remedios", "pozuelo", "clave", "2001:db8"] {
                assert!(!hidden.contains(name), "{hidden}");
            }
            assert!(hidden.contains(kept), "{hidden}");
        }
        // Lo que no es un destino se queda igual.
        for text in [
            "echo 'a @ b'",
            "npm i caja@1.2.3",
            "curl http://localhost:3000/",
        ] {
            assert_eq!(foreign(text), text);
        }
    });
    plain_mode(|| assert_eq!(foreign("ssh ana@srv.lan"), "ssh ana@srv.lan"));
}

/// Un registro lleva en su nombre el de la sesión, con los espacios
/// cambiados: del fichero solo se enseña la fecha.
#[test]
fn the_file_of_a_session_does_not_name_it() {
    let log = Path::new("/home/ana/registros/Web_de_Lugo_20260131-101500-2.log");
    let renamed = Path::new("/tmp/demo para_Lugo.cast");
    presenting(|| {
        learn(&[(Kind::User, "ana".into())]);
        let shown = session_file(log);
        assert!(!shown.contains("Lugo") && !shown.contains("ana"), "{shown}");
        assert!(shown.ends_with("…_20260131-101500-2.log"), "{shown}");
        assert_eq!(session_file(renamed), "/tmp/….cast");
    });
    plain_mode(|| assert_eq!(session_file(log), log.display().to_string()));
}

/// Un usuario de Windows también se nombra por partes, y puede llevar
/// espacios.
#[test]
fn a_windows_user_is_hidden_with_its_domain() {
    presenting(|| {
        learn_session(&host("", "10.4.9.1", "SEGOVIA\\Fermín"));
        learn_session(&host("", "10.4.9.2", "fermina@segovia.lan"));
        for text in [
            "SEGOVIA\\Fermín",
            "dominio SEGOVIA",
            "usuario Fermín",
            "fermina · segovia.lan",
        ] {
            let hidden = names(text).to_lowercase();
            assert!(
                !hidden.contains("segovia") && !hidden.contains("fermí"),
                "{hidden}"
            );
            assert!(!hidden.contains("fermina"), "{hidden}");
        }
        let hidden = target("Fulgencio Pérez@10.4.9.3:3389");
        assert!(
            !hidden.contains("Pérez") && !hidden.contains("Fulgencio"),
            "{hidden}"
        );
        assert!(hidden.ends_with(":3389"), "{hidden}");
    });
}

/// Un nombre que cuenta un servidor o el de una entrada de un gestor de
/// contraseñas se tapa donde sale, pero no se apunta: muchos son palabras
/// corrientes, que saldrían tapadas en cualquier frase.
#[test]
fn a_name_told_by_a_server_is_not_remembered() {
    presenting(|| {
        for hidden in [entry("zzbancopropio"), told(Kind::User, "zzcorreopropio")] {
            assert!(!hidden.contains("propio"), "{hidden}");
        }
        for text in ["Se abre zzbancopropio", "Se abre zzcorreopropio"] {
            assert_eq!(message(text), text);
        }
        assert!(told(Kind::User, " ").trim().is_empty());
    });
    plain_mode(|| assert_eq!(told(Kind::User, "zzcorreopropio"), "zzcorreopropio"));
}

/// Un nombre unido a otra cosa con un guion, y los que solo se conocen por el
/// destino de un túnel o por el dominio de Windows.
#[test]
fn a_name_joined_to_something_else_is_hidden_too() {
    presenting(|| {
        let mut session = host("zzguion", "zzguion.example.net", "zzana");
        session.rdp.domain = "ZZDOMINIO".into();
        session.tunnels = vec![crate::model::Tunnel {
            kind: crate::model::TunnelKind::Local,
            listen_host: "127.0.0.1".into(),
            listen_port: 8080,
            target_host: "zzdestino.example.net".into(),
            target_port: 80,
        }];
        learn_session(&session);
        for text in [
            "copia-zzguion-2026.tar",
            "ZZDOMINIO\\zzana",
            "zzdestino.example.net:80",
        ] {
            let hidden = names(text).to_lowercase();
            assert!(!hidden.contains("zz"), "{hidden}");
        }
    });
}

/// Los recursos de red se reconocen por su forma, aunque no se conozca el
/// equipo.
#[test]
fn a_network_share_does_not_name_its_server() {
    presenting(|| {
        for text in ["//zznas/copias", "zznas:/copias", "\\\\zznas\\copias"] {
            let hidden = foreign(text);
            assert!(
                !hidden.contains("zznas") && hidden.contains("copias"),
                "{hidden}"
            );
        }
        assert_eq!(foreign("PATH=a=b:/c"), "PATH=a=b:/c");
    });
}
