use super::*;
use crate::model::{Folder, Node};

fn address(request: &Request) -> &Address {
    match &request.target {
        Target::Address(address) => address,
        other => panic!("se esperaba una dirección: {other:?}"),
    }
}

fn url(text: &str) -> Address {
    let request = parse_url(text).unwrap_or_else(|e| panic!("{text}: {e}"));
    assert_eq!(request.origin, Origin::Link);
    address(&request).clone()
}

fn open(args: &[&str]) -> Vec<Request> {
    match parse_args(args).unwrap_or_else(|e| panic!("{args:?}: {e}")) {
        Command::Open(requests) => requests,
        other => panic!("{args:?}: {other:?}"),
    }
}

#[test]
fn urls_of_every_scheme() {
    let a = url("ssh://ana@servidor.example.org:2222");
    assert_eq!(
        (a.protocol, a.user.as_str(), a.host.as_str(), a.port),
        (Protocol::Ssh, "ana", "servidor.example.org", Some(2222))
    );
    assert_eq!(a.port(), 2222);
    // Sin puerto, el del protocolo; sin usuario, vacío.
    let a = url("sftp://10.0.0.5");
    assert_eq!(
        (a.protocol, a.user.as_str(), a.port, a.port()),
        (Protocol::Sftp, "", None, 22)
    );
    assert_eq!(url("rdp://winsrv").port(), 3389);
    assert_eq!(url("vnc://pc-oficina:5901").port(), 5901);
    assert_eq!(url("telnet://switch").port(), 23);
    // El esquema, sin distinguir mayúsculas; el puerto vacío es el de siempre.
    let a = url("SSH://root@HOST.example:");
    assert_eq!(
        (a.protocol, a.host.as_str(), a.port),
        (Protocol::Ssh, "HOST.example", None)
    );
    // La sesión de la conexión rápida.
    let s = url("telnet://ana@switch:2323").session();
    assert_eq!(
        (
            s.protocol,
            s.host.as_str(),
            s.port,
            s.username.as_str(),
            s.name.as_str()
        ),
        (Protocol::Telnet, "switch", 2323, "ana", "")
    );
}

#[test]
fn users_with_percent_encoding_and_ipv6() {
    let a = url("ssh://ana%40corp@equipo");
    assert_eq!((a.user.as_str(), a.host.as_str()), ("ana@corp", "equipo"));
    let a = url("ssh://Jos%C3%A9%20Luis@equipo");
    assert_eq!(a.user, "José Luis");
    // Al enseñarla, la «@» del usuario sigue codificada: no puede pasar
    // por la del equipo.
    assert_eq!(
        url("ssh://ana%40corp@equipo").url(),
        "ssh://ana%40corp@equipo:22"
    );
    assert_eq!(
        url("ssh://Jos%C3%A9%20Luis@equipo").url(),
        "ssh://José%20Luis@equipo:22"
    );
    let a = url("ssh://u@[fe80::1]:22022");
    assert_eq!((a.host.as_str(), a.port), ("fe80::1", Some(22022)));
    assert_eq!(a.url(), "ssh://u@[fe80::1]:22022");
    let a = url("vnc://[2001:DB8:0:0::1]");
    assert_eq!((a.host.as_str(), a.port()), ("2001:db8::1", 5900));
    // Una IPv6 sin corchetes, en un enlace, no.
    assert!(parse_url("ssh://u@fe80::1").is_err());
    // Codificaciones rotas.
    assert!(parse_url("ssh://ana%4@equipo").is_err());
    assert!(parse_url("ssh://ana%zz@equipo").is_err());
    assert!(parse_url("ssh://%ff%fe@equipo").is_err());
}

#[test]
fn sftp_paths() {
    let a = url("sftp://ana@equipo/srv/www%20datos");
    assert_eq!(a.path.as_deref(), Some("/srv/www datos"));
    assert_eq!(a.url(), "sftp://ana@equipo:22/srv/www%20datos");
    // `/~/…`: relativa a la carpeta personal.
    let a = url("sftp://equipo/~/fotos");
    assert_eq!(a.path.as_deref(), Some("~/fotos"));
    assert_eq!(a.url(), "sftp://equipo:22/~/fotos");
    assert_eq!(url("sftp://equipo/~").path.as_deref(), Some("~"));
    assert_eq!(url("sftp://equipo/").path, None);
    // Otro protocolo no usa la ruta: se ignora y se avisa.
    let request = parse_url("ssh://equipo/etc/passwd").unwrap();
    assert_eq!(address(&request).path, None);
    assert_eq!(request.notices, [Notice::Path]);
}

#[test]
fn passwords_and_parameters_are_ignored() {
    let request = parse_url("ssh://ana:secreta@equipo:22").unwrap();
    let a = address(&request);
    assert_eq!((a.user.as_str(), a.host.as_str()), ("ana", "equipo"));
    assert_eq!(request.notices, [Notice::Password]);
    assert!(!format!("{request:?}").contains("secreta"));
    // Una contraseña vacía no es nada que avisar.
    assert!(parse_url("ssh://ana:@equipo").unwrap().notices.is_empty());
    // Parámetros de consulta, fragmento y parámetros de conexión (los del
    // borrador de los URI de SSH): fuera, con aviso.
    for text in [
        "ssh://ana@equipo?ProxyCommand=rm%20-rf%20~",
        "ssh://ana@equipo#x",
        "ssh://ana;fingerprint=ssh-rsa-xx@equipo",
        "ssh://ana;x=1:clave@equipo/?a=b#c",
    ] {
        let request = parse_url(text).unwrap_or_else(|e| panic!("{text}: {e}"));
        let a = address(&request);
        assert_eq!(
            (a.user.as_str(), a.host.as_str(), a.port),
            ("ana", "equipo", None),
            "{text}"
        );
        assert!(request.notices.contains(&Notice::Parameters), "{text}");
    }
    let request = parse_url("ssh://ana;x=1:clave@equipo/?a=b#c").unwrap();
    assert_eq!(request.notices, [Notice::Parameters, Notice::Password]);
}

#[test]
fn hostile_links_are_refused() {
    for text in [
        // Opciones disfrazadas de equipo o de usuario.
        "ssh://-oProxyCommand=calc",
        "ssh://-oProxyCommand=calc@equipo",
        "ssh://ana@-equipo",
        "ssh://%2DoProxyCommand=calc@equipo",
        "ssh://.equipo",
        // Espacios, controles e invisibles (también codificados).
        "ssh://ana@equipo uno",
        "ssh://ana@equipo\n",
        "ssh://ana%0A@equipo",
        "ssh://ana%00@equipo",
        "ssh://ana%E2%80%AE@equipo",
        "ssh://ana%E2%80%8B@equipo",
        "ssh://%20ana@equipo",
        "ssh://ana@equi%70o",
        "ssh://ana@equipo%0A",
        "sftp://equipo/ruta%0Aotra",
        "sftp://equipo/ruta%E2%80%AE",
        // Equipos que no son un nombre ni una dirección.
        "ssh://ana@equipo;rm",
        "ssh://ana@equ$po",
        "ssh://ana@",
        "ssh://ana@:22",
        "ssh://",
        "ssh://ana@equipo@otro",
        "ssh://ana@[fe80::1",
        "ssh://ana@[no-es-ipv6]:22",
        "ssh://ana@[fe80::1%25eth0]",
        "ssh://ana@[fe80::1]x",
        // Puertos.
        "ssh://ana@equipo:0",
        "ssh://ana@equipo:65536",
        "ssh://ana@equipo:+22",
        "ssh://ana@equipo:22a",
        "ssh://ana@equipo:000022",
        // Esquemas y formas que no son.
        "http://equipo",
        "file:///etc/passwd",
        "ssh:equipo",
        "ssh:/equipo",
        "ssh",
        "",
    ] {
        assert!(parse_url(text).is_err(), "se aceptó {text:?}");
    }
    // Ni en el usuario un nombre larguísimo, ni enlaces enormes.
    assert!(parse_url(&format!("ssh://{}@equipo", "a".repeat(200))).is_err());
    assert!(parse_url(&format!("ssh://ana@{}", "a".repeat(300))).is_err());
    assert!(parse_url(&format!("sftp://equipo/{}", "a".repeat(3000))).is_err());
    // Los acentos, en el nombre del equipo, en su forma xn--.
    assert!(parse_url("ssh://ana@espa%C3%B1a.es").is_err());
    assert!(parse_url("ssh://ana@españa.es").is_err());
    assert_eq!(url("ssh://ana@xn--espaa-rta.es").host, "xn--espaa-rta.es");
}

#[test]
fn error_messages_do_not_carry_hidden_characters() {
    let error = parse_url("ftp://\u{202e}x").unwrap_err();
    assert!(!error.contains('\u{202e}'), "{error:?}");
    let error = parse_args(&["--\u{202e}x"]).unwrap_err();
    assert!(!error.contains('\u{202e}'), "{error:?}");
    assert_eq!(shown("a\u{202e}b\nc"), "a\u{fffd}b\u{fffd}c");
    assert_eq!(shown(&"x".repeat(100)).chars().count(), 81);
}

#[test]
fn microsoft_rdp_links_give_only_host_port_and_user() {
    let request = parse_url(
        "rdp://full%20address=s:winsrv.corp:3390&username=s:CORP%5Cana&audiomode=i:2\
         &alternate%20shell=s:cmd.exe%20/c%20calc&drivestoredirect=s:*",
    )
    .unwrap();
    let a = address(&request);
    assert_eq!(
        (a.protocol, a.host.as_str(), a.port, a.user.as_str()),
        (Protocol::Rdp, "winsrv.corp", Some(3390), "CORP\\ana")
    );
    assert_eq!(request.notices, [Notice::Parameters]);
    let a = url("rdp://full%20address=s:[fe80::2]&server%20port=i:3391");
    assert_eq!((a.host.as_str(), a.port), ("fe80::2", Some(3391)));
    let request = parse_url("rdp://full%20address=s:pc&password%2051=b:0102").unwrap();
    assert_eq!(request.notices, [Notice::Password]);
    assert!(parse_url("rdp://username=s:ana").is_err());
    assert!(parse_url("rdp://full%20address=s:-pc").is_err());
    assert!(parse_url("rdp://full%20address=s:pc&username=s:-x").is_err());
    // Y la forma de siempre sigue valiendo.
    assert_eq!(url("rdp://ana@winsrv:3390").user, "ana");
}

#[test]
fn typed_targets() {
    let requests = open(&[
        "ssh",
        "ana@servidor:2222",
        "rdp",
        "winsrv",
        "telnet",
        "u@[::1]:2323",
    ]);
    assert_eq!(requests.len(), 3);
    assert!(requests.iter().all(|r| r.origin == Origin::Typed));
    let a = address(&requests[0]);
    assert_eq!(
        (a.protocol, a.user.as_str(), a.host.as_str(), a.port),
        (Protocol::Ssh, "ana", "servidor", Some(2222))
    );
    assert_eq!(address(&requests[1]).port(), 3389);
    assert_eq!(address(&requests[2]).host, "::1");
    // Tecleado, una IPv6 sin corchetes vale (sin puerto), y el usuario puede
    // llevar una «@».
    let a = address(&open(&["sftp", "ana@corp@fe80::1"])[0]).clone();
    assert_eq!(
        (a.user.as_str(), a.host.as_str(), a.port),
        ("ana@corp", "fe80::1", None)
    );
    // La contraseña tecleada también se ignora.
    let request = &open(&["SSH", "ana:clave@equipo"])[0];
    assert_eq!(address(request).user, "ana");
    assert_eq!(request.notices, [Notice::Password]);
    // Opciones de ssh, no.
    for args in [
        &["ssh", "-oProxyCommand=calc"][..],
        &["ssh", "-p", "22", "equipo"],
        &["ssh", "-l@equipo"],
        &["ssh", "ana@equipo:x"],
        &["ssh", "ana@equipo uno"],
        &["ssh", "ana\t@equipo"],
        &["ssh"],
        &["serie", "COM3"],
    ] {
        assert!(parse_args(args).is_err(), "se aceptó {args:?}");
    }
}

#[test]
fn arguments_options_and_limits() {
    assert_eq!(parse_args::<&str>(&[]), Ok(Command::Open(vec![])));
    for help in ["-h", "--help", "--ayuda"] {
        assert_eq!(parse_args(&[help]), Ok(Command::Help));
    }
    assert_eq!(parse_args(&["--version"]), Ok(Command::Version));
    assert_eq!(parse_args(&["-V"]), Ok(Command::Version));
    // La ayuda gana: no se abre nada.
    assert_eq!(parse_args(&["ssh://equipo", "--help"]), Ok(Command::Help));
    // Varios destinos, en su orden.
    let requests = open(&[
        "ssh://a@uno",
        "sftp",
        "b@dos",
        "--abrir",
        "Web / prod",
        "--open=tres",
    ]);
    assert_eq!(requests.len(), 4);
    assert_eq!(requests[0].origin, Origin::Link);
    assert_eq!(requests[2].target, Target::Saved("Web / prod".into()));
    assert_eq!(requests[3].target, Target::Saved("tres".into()));
    assert!(requests[2..].iter().all(|r| r.origin == Origin::Typed));
    for args in [
        &["--abrir"][..],
        &["--abrir", ""],
        &["--open="],
        &["--abrir", "con\ncontrol"],
        &["--borrar-todo"],
        &["-x"],
        &["equipo"],
        &["ana@equipo"],
        &["ssh://ana@equipo", "basura"],
    ] {
        assert!(parse_args(args).is_err(), "se aceptó {args:?}");
    }
    let many: Vec<String> = (0..=MAX_TARGETS).map(|i| format!("ssh://e{i}")).collect();
    assert!(parse_args(&many).is_err());
    let many: Vec<String> = (0..MAX_TARGETS).map(|i| format!("ssh://e{i}")).collect();
    assert_eq!(
        open(&many.iter().map(String::as_str).collect::<Vec<_>>()).len(),
        MAX_TARGETS
    );
    let huge: Vec<&str> = vec!["-h"; MAX_ARGS + 1];
    assert!(parse_args(&huge).is_err());
}

#[test]
fn the_link_flag_takes_exactly_one_link() {
    // Como lo pasa el sistema: un enlace, o nada (desde el menú).
    assert_eq!(parse_args(&[LINK_FLAG]), Ok(Command::Open(vec![])));
    let requests = open(&[LINK_FLAG, "ssh://ana@equipo"]);
    assert_eq!((requests.len(), requests[0].origin), (1, Origin::Link));
    assert_eq!(open(&["--link", "vnc://pc"]).len(), 1);
    // Unas comillas metidas en la dirección partirían el enlace en varios
    // argumentos: entonces no se abre nada.
    for args in [
        &[LINK_FLAG, "ssh://x", "--abrir", "prod"][..],
        &[LINK_FLAG, "ssh://x", "ssh://y"],
        &[LINK_FLAG, "ssh", "ana@equipo"],
        &[LINK_FLAG, "--abrir", "prod"],
        &[LINK_FLAG, "--help"],
    ] {
        assert!(parse_args(args).is_err(), "se aceptó {args:?}");
    }
}

#[test]
fn non_utf8_arguments_are_errors() {
    use std::ffi::OsString;
    let ok = args_as_text([OsString::from("ssh://equipo")]).unwrap();
    assert_eq!(ok, ["ssh://equipo"]);
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        assert!(args_as_text([OsString::from_vec(vec![b's', 0xff])]).is_err());
    }
}

fn tree() -> (Tree, [Uuid; 5]) {
    let session = |name: &str, protocol: Protocol, host: &str, port: u16, user: &str| Session {
        name: name.into(),
        protocol,
        host: host.into(),
        port,
        username: user.into(),
        ..Default::default()
    };
    let web = session("web", Protocol::Ssh, "web.example.org", 22, "");
    let web_sftp = session(
        "web ficheros",
        Protocol::Sftp,
        "WEB.example.org",
        22,
        "deploy",
    );
    let other_web = session("web", Protocol::Ssh, "web2.example.org", 2222, "ana");
    let desktop = session("escritorio", Protocol::Rdp, "pc", 3389, "ana");
    let root = session("Raíz", Protocol::Vnc, "fe80::1", 5900, "");
    let ids = [web.id, web_sftp.id, other_web.id, desktop.id, root.id];
    let tree = Tree {
        nodes: vec![
            Node::Folder(Folder {
                id: Uuid::new_v4(),
                name: "Producción".into(),
                defaults: crate::model::FolderDefaults {
                    username: "admin".into(),
                    ..Default::default()
                },
                children: vec![
                    Node::Session(web),
                    Node::Session(web_sftp),
                    Node::Folder(Folder {
                        id: Uuid::new_v4(),
                        name: "Viejos".into(),
                        defaults: Default::default(),
                        children: vec![Node::Session(other_web)],
                        inventory: None,
                    }),
                ],
                inventory: None,
            }),
            Node::Session(desktop),
            Node::Session(root),
        ],
    };
    (tree, ids)
}

#[test]
fn saved_hosts_by_id_path_or_name() {
    let (tree, [web, web_sftp, other_web, desktop, root]) = tree();
    assert_eq!(find_saved(&tree, &web.to_string()), Ok(web));
    assert_eq!(find_saved(&tree, "Producción/web"), Ok(web));
    assert_eq!(
        find_saved(&tree, " Producción / Viejos / web "),
        Ok(other_web)
    );
    assert_eq!(find_saved(&tree, "web ficheros"), Ok(web_sftp));
    assert_eq!(find_saved(&tree, "escritorio"), Ok(desktop));
    // Sin distinguir mayúsculas, si no hay uno exacto.
    assert_eq!(find_saved(&tree, "ESCRITORIO"), Ok(desktop));
    assert_eq!(find_saved(&tree, "raíz"), Ok(root));
    // Dos con el mismo nombre: hay que dar la ruta.
    let error = find_saved(&tree, "web").unwrap_err();
    assert!(error.contains("Carpeta/Sub/Nombre"), "{error}");
    assert!(find_saved(&tree, "no existe").is_err());
    assert!(find_saved(&tree, &Uuid::new_v4().to_string()).is_err());
    // Lo que comprueba la línea de órdenes antes de abrir la ventana.
    let requests = open(&["--abrir", "escritorio", "ssh://equipo"]);
    assert_eq!(check_saved(&requests, &tree), Ok(()));
    assert!(check_saved(&open(&["--abrir", "web"]), &tree).is_err());
}

#[test]
fn links_find_their_saved_host() {
    let (tree, [web, web_sftp, other_web, desktop, root]) = tree();
    let find = |text: &str| find_match(&tree, &url(text));
    // El mismo protocolo primero; el usuario heredado de la carpeta cuenta.
    assert_eq!(find("ssh://web.example.org"), Some(web));
    assert_eq!(find("ssh://admin@web.example.org:22"), Some(web));
    assert_eq!(find("sftp://web.example.org"), Some(web_sftp));
    assert_eq!(find("sftp://deploy@web.example.org/srv"), Some(web_sftp));
    // SSH y SFTP van juntos: un ssh:// puede usar la ficha SFTP.
    assert_eq!(find("ssh://deploy@web.example.org"), Some(web_sftp));
    // Otro usuario u otro puerto: no es ese equipo.
    assert_eq!(find("ssh://root@web.example.org"), None);
    assert_eq!(find("ssh://web.example.org:2200"), None);
    // Sin puerto, cualquiera; con él, el suyo.
    assert_eq!(find("ssh://web2.example.org"), Some(other_web));
    assert_eq!(find("ssh://ana@web2.example.org:2222"), Some(other_web));
    assert_eq!(find("rdp://pc"), Some(desktop));
    assert_eq!(find("vnc://pc"), None);
    assert_eq!(find("vnc://[fe80::1]"), Some(root));
    assert_eq!(find("telnet://web.example.org"), None);
}

#[test]
fn help_and_version_mention_what_matters() {
    let help = help("godremote");
    for needle in [
        "godremote [",
        "ssh://",
        "--abrir",
        "--help",
        "--version",
        LINK_FLAG,
    ] {
        assert!(help.contains(needle), "falta {needle} en la ayuda:\n{help}");
    }
    assert!(version().contains(env!("CARGO_PKG_VERSION")));
    for notice in [Notice::Password, Notice::Parameters, Notice::Path] {
        assert!(!notice.text().is_empty());
    }
}

#[test]
fn workspaces_are_opened_by_name() {
    let requests = open(&[
        "--espacio",
        "Guardia",
        "--workspace=Noche de guardia",
        "--espacio= Con espacios ",
        "ssh://ana@equipo",
    ]);
    let targets: Vec<&Target> = requests.iter().map(|r| &r.target).collect();
    let link = parse_url("ssh://ana@equipo").unwrap().target;
    assert_eq!(
        targets,
        [
            &Target::Workspace("Guardia".into()),
            &Target::Workspace("Noche de guardia".into()),
            &Target::Workspace("Con espacios".into()),
            &link,
        ]
    );
    // Se teclea: no se confirma, como `--abrir`.
    assert!(requests[..3].iter().all(|r| r.origin == Origin::Typed));
    assert_eq!(
        open(&["--workspace", "Guardia"])[0].target,
        Target::Workspace("Guardia".into())
    );
    for args in [
        &["--espacio"][..],
        &["--espacio", ""],
        &["--espacio", "   "],
        &["--espacio="],
        &["--workspace", "con\ncontrol"],
        &["--espacio", "invisible\u{200b}"],
        &[LINK_FLAG, "ssh://x", "--espacio", "Guardia"],
    ] {
        assert!(parse_args(args).is_err(), "se aceptó {args:?}");
    }
    // Lo que va detrás de --espacio es el nombre, aunque parezca otra cosa.
    assert_eq!(
        open(&["--espacio", "--help"])[0].target,
        Target::Workspace("--help".into())
    );
    let long = "x".repeat(MAX_NAME + 1);
    assert!(parse_args(&["--espacio", long.as_str()]).is_err());
    assert!(help("godremote").contains("--espacio"));

    // Al arrancar se comprueba que existe.
    let mut store = crate::workspaces::WorkspaceStore::default();
    store.upsert(crate::workspaces::Workspace::new("Guardia"));
    assert_eq!(
        check_workspaces(&open(&["--espacio", "guardia"]), &store),
        Ok(())
    );
    let error = check_workspaces(&open(&["--espacio", "Otro"]), &store).unwrap_err();
    assert!(error.contains("«Otro»"), "{error}");
}
