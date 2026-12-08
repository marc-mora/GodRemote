use super::*;
use crate::model::{Node, Tree};
use crate::proxy::ProxyKind;

fn host(name: &str) -> Session {
    Session {
        name: name.into(),
        host: format!("{name}.ejemplo.org"),
        username: "ana".into(),
        ..Default::default()
    }
}

fn office() -> NetProfile {
    NetProfile {
        name: "Oficina".into(),
        proxy: ProxySettings {
            kind: ProxyKind::Http,
            host: "netskope.empresa".into(),
            port: 8080,
            ..Default::default()
        },
        detect: Detect {
            domains: "corp.empresa.com".into(),
            wifi: "Empresa-WiFi, Empresa-Invitados".into(),
            resolves: "intranet.empresa.com".into(),
        },
        ..NetProfile::new("Oficina")
    }
}

#[test]
fn the_host_card_beats_the_folder_and_the_folder_beats_the_profile() {
    let mut tree = Tree::default();
    let folder = tree.add_folder(None, "Madrid");
    let bastion = host("bastion");
    tree.upsert_session(None, bastion.clone());
    let jump_of_folder = Uuid::new_v4();
    let jump_of_profile = Uuid::new_v4();
    if let Some(Node::Folder(f)) = tree.find_mut(folder) {
        f.defaults.jumps = Some(vec![jump_of_folder]);
    }
    let profile = Active {
        name: "Oficina".into(),
        jumps: vec![jump_of_profile],
    };

    // Un equipo con sus propios saltos: los suyos.
    let mut own = host("web-01");
    own.jumps = vec![bastion.id];
    tree.upsert_session(Some(folder), own.clone());
    let resolved = tree.resolved_session(own.id).unwrap();
    assert_eq!(
        jumps_for(&resolved, Some(&profile)),
        (JumpSource::Own, vec![bastion.id])
    );

    // Uno que hereda de su carpeta: los de la carpeta.
    let mut heir = host("web-02");
    heir.inherit_jumps = true;
    tree.upsert_session(Some(folder), heir.clone());
    let resolved = tree.resolved_session(heir.id).unwrap();
    assert_eq!(
        jumps_for(&resolved, Some(&profile)),
        (JumpSource::Folder, vec![jump_of_folder])
    );

    // Y si la carpeta dice «sin saltos», manda igual: no entra el perfil.
    if let Some(Node::Folder(f)) = tree.find_mut(folder) {
        f.defaults.jumps = Some(vec![]);
    }
    let resolved = tree.resolved_session(heir.id).unwrap();
    assert_eq!(
        jumps_for(&resolved, Some(&profile)),
        (JumpSource::Folder, vec![])
    );

    // Uno que no dice nada: los del perfil…
    let quiet = host("web-03");
    tree.upsert_session(None, quiet.clone());
    let resolved = tree.resolved_session(quiet.id).unwrap();
    assert_eq!(
        jumps_for(&resolved, Some(&profile)),
        (JumpSource::Profile, vec![jump_of_profile])
    );
    // …y sin perfil, conexión directa.
    assert_eq!(jumps_for(&resolved, None), (JumpSource::Direct, vec![]));
    // Un perfil sin saltos tampoco pone nada.
    let empty = Active {
        name: "Casa".into(),
        jumps: vec![],
    };
    assert_eq!(
        jumps_for(&resolved, Some(&empty)),
        (JumpSource::Direct, vec![])
    );

    // El propio salto del perfil no salta a través de sí mismo.
    let itself = Active {
        name: "Oficina".into(),
        jumps: vec![quiet.id, jump_of_profile],
    };
    assert_eq!(
        jumps_for(&resolved, Some(&itself)),
        (JumpSource::Profile, vec![jump_of_profile])
    );
    // Y si el perfil solo salta por él mismo, conexión directa.
    let only_itself = Active {
        name: "Oficina".into(),
        jumps: vec![quiet.id],
    };
    assert_eq!(
        jumps_for(&resolved, Some(&only_itself)),
        (JumpSource::Direct, vec![])
    );

    // Un escritorio remoto con el cliente del sistema no sabe de saltos: el
    // perfil no le pone ninguno.
    let mut desktop = host("win-01");
    desktop.protocol = crate::model::Protocol::Rdp;
    desktop.rdp.embedded = false;
    assert_eq!(
        jumps_for(&desktop, Some(&profile)),
        (JumpSource::Direct, vec![])
    );
    desktop.rdp.embedded = true;
    assert_eq!(
        jumps_for(&desktop, Some(&profile)),
        (JumpSource::Profile, vec![jump_of_profile])
    );
}

#[test]
fn what_is_in_force_fills_only_what_nobody_says() {
    // (El perfil en vigor es global: se deja como estaba al terminar.)
    let before = current();
    let jump = Uuid::new_v4();
    set(Some(Active {
        name: "Oficina".into(),
        jumps: vec![jump],
    }));
    assert_eq!(current().map(|a| a.name.clone()), Some("Oficina".into()));

    let mut quiet = host("web-01");
    assert_eq!(fill(&mut quiet).as_deref(), Some("Oficina"));
    assert_eq!(quiet.jumps, vec![jump]);
    // Ya con saltos, no se toca (y se puede llamar dos veces).
    assert_eq!(fill(&mut quiet), None);
    assert_eq!(quiet.jumps, vec![jump]);

    let mut mine = host("web-02");
    let own = Uuid::new_v4();
    mine.jumps = vec![own];
    assert_eq!(fill(&mut mine), None);
    assert_eq!(mine.jumps, vec![own]);

    set(None);
    let mut quiet = host("web-03");
    assert_eq!(fill(&mut quiet), None);
    assert!(quiet.jumps.is_empty());
    set(before.map(|active| (*active).clone()));
}

#[test]
fn the_network_is_recognized_by_the_signals_of_this_computer() {
    let profiles = vec![
        office(),
        NetProfile {
            detect: Detect {
                wifi: "Casa".into(),
                ..Default::default()
            },
            ..NetProfile::new("Casa")
        },
        // Sin reglas: nunca se detecta solo.
        NetProfile::new("A mano"),
    ];
    let office_id = profiles[0].id;
    let home_id = profiles[1].id;

    // Por el sufijo DNS (el propio o uno más hondo).
    for domain in ["corp.empresa.com", "oficina.corp.empresa.com"] {
        let signals = Signals {
            domains: vec![domain.into()],
            ..Default::default()
        };
        assert_eq!(choose(&profiles, &signals), Some(office_id), "{domain}");
    }
    // Por la red inalámbrica, sin fijarse en mayúsculas.
    let signals = Signals {
        wifi: Some("empresa-wifi".into()),
        ..Default::default()
    };
    assert_eq!(choose(&profiles, &signals), Some(office_id));
    let signals = Signals {
        wifi: Some("Casa".into()),
        ..Default::default()
    };
    assert_eq!(choose(&profiles, &signals), Some(home_id));
    // Por un nombre interno que resuelve.
    let signals = Signals {
        resolved: vec!["intranet.empresa.com".into()],
        ..Default::default()
    };
    assert_eq!(choose(&profiles, &signals), Some(office_id));
    // Lo que no cuadra no elige nada.
    for signals in [
        Signals::default(),
        Signals {
            domains: vec!["otra.empresa.com".into(), "empresa.com".into()],
            wifi: Some("Bar de la esquina".into()),
            resolved: vec![],
        },
    ] {
        assert_eq!(choose(&profiles, &signals), None);
    }
    // Con dos que cuadren, el primero de la lista.
    let signals = Signals {
        domains: vec!["corp.empresa.com".into()],
        wifi: Some("Casa".into()),
        resolved: vec![],
    };
    assert_eq!(choose(&profiles, &signals), Some(office_id));

    // Los nombres que hay que preguntar son los de todos los perfiles.
    assert_eq!(
        watched_hosts(&profiles),
        vec!["intranet.empresa.com".to_string()]
    );
    assert!(watched_hosts(&[]).is_empty());
}

#[test]
fn the_signals_are_read_from_what_the_system_says() {
    let resolv = "# generado\n\
         domain corp.empresa.com\n\
         search corp.empresa.com empresa.com.\n\
         nameserver 10.0.0.1\n\
         search .\n";
    assert_eq!(
        resolv_conf_domains(resolv),
        ["corp.empresa.com", "empresa.com"]
    );
    assert!(resolv_conf_domains("nameserver 1.1.1.1\n").is_empty());
    assert!(resolv_conf_domains("# search no.cuenta\n").is_empty());

    assert_eq!(
        wifi_from_nmcli("no:Vecinos\nyes:Empresa-WiFi\nno:Otra\n").as_deref(),
        Some("Empresa-WiFi")
    );
    assert_eq!(wifi_from_nmcli("no:Vecinos\n"), None);
    assert_eq!(wifi_from_nmcli(""), None);

    let netsh = "    Nombre                 : Wi-Fi\n    \
                 BSSID                  : 00:11:22:33:44:55\n    \
                 SSID                   : Empresa-WiFi\n";
    assert_eq!(wifi_from_netsh(netsh).as_deref(), Some("Empresa-WiFi"));
    assert_eq!(wifi_from_netsh("    BSSID : 00:11:22\n"), None);

    assert_eq!(
        wifi_from_networksetup("Current Wi-Fi Network: Casa\n").as_deref(),
        Some("Casa")
    );
    assert_eq!(
        wifi_from_networksetup("You are not associated with an AirPort network.\n"),
        None
    );
    assert_eq!(wifi_from_networksetup(""), None);
}

#[test]
fn the_detector_asks_once_at_a_time_and_waits_its_turn() {
    let signals = Signals {
        domains: vec!["corp.empresa.com".into()],
        ..Default::default()
    };
    let mut detector = Detector::default();
    let start = Instant::now();
    // Sin detección y sin que nadie la pida, no se mira nada.
    assert_eq!(detector.tick(start, false, Signals::default), None);
    assert!(!detector.busy());

    // Con la detección puesta se pide la primera vez.
    let made = signals.clone();
    assert_eq!(detector.tick(start, true, move || made), None);
    assert!(detector.busy());
    // Mientras hay una en marcha no se lanza otra.
    assert_eq!(
        detector.tick(start, true, || panic!("otra recogida a la vez")),
        None
    );

    // Las señales llegan cuando el hilo termina (se espera a eso, no a un
    // tiempo).
    let got = loop {
        if let Some(got) = detector.tick(start, true, || panic!("otra recogida a la vez")) {
            break got;
        }
        std::thread::yield_now();
    };
    assert_eq!(got, signals);
    assert!(!detector.busy());

    // Recién mirado no se vuelve a mirar…
    assert_eq!(
        detector.tick(start, true, || panic!("demasiado pronto")),
        None
    );
    // …pero al pedirlo a mano, sí (aunque la detección esté quitada).
    detector.ask();
    let made = signals.clone();
    assert_eq!(detector.tick(start, false, move || made), None);
    assert!(detector.busy());
    let got = loop {
        if let Some(got) = detector.tick(start, false, || panic!("otra recogida a la vez")) {
            break got;
        }
        std::thread::yield_now();
    };
    assert_eq!(got, signals);

    // Y pasado el rato, otra vez sola.
    let later = start + EVERY;
    let made = signals.clone();
    assert_eq!(detector.tick(later, true, move || made), None);
    assert!(detector.busy());
}

#[test]
fn old_settings_without_profiles_load_and_the_new_ones_travel() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    // Un fichero de antes de los perfiles: ni perfiles, ni detección, y el
    // proxy general sigue en su sitio.
    std::fs::write(
        &path,
        r#"{"tema":"Nord","proxy":{"tipo":"http","servidor":"proxy.viejo","puerto":3128}}"#,
    )
    .unwrap();
    let old = Settings::load(&path);
    assert!(old.net_profiles.is_empty() && old.net_profile.is_none() && !old.net_detect);
    assert_eq!(old.proxy.host, "proxy.viejo");
    // Sin perfil manda el proxy de los ajustes.
    let (proxy, key) = proxy_of(&old);
    assert_eq!(
        (proxy.host.as_str(), key.as_str()),
        ("proxy.viejo", "proxy/password")
    );
    assert!(active_of(&old).is_none());

    // Con perfiles: manda el del perfil activo, con su clave del baúl.
    let mut settings = old.clone();
    let office = office();
    settings.net_profiles = vec![office.clone(), NetProfile::new("Casa")];
    settings.net_profile = Some(office.id);
    settings.net_detect = true;
    let (proxy, key) = proxy_of(&settings);
    assert_eq!(proxy.host, "netskope.empresa");
    assert_eq!(key, format!("perfil_red/{}/proxy", office.id));
    assert_eq!(active_of(&settings).map(|p| p.id), Some(office.id));
    // Y el agente: el del perfil si lo elige, y si no el de los ajustes.
    settings.ssh_agent_path = "~/.ssh/agente".into();
    assert_eq!(agent_of(&settings), (settings.agent, "~/.ssh/agente"));
    settings.net_profiles[0].agent = Some(AgentSetup {
        choice: AgentChoice::Pageant,
        path: "\\\\.\\pipe\\agente".into(),
    });
    assert_eq!(
        agent_of(&settings),
        (AgentChoice::Pageant, "\\\\.\\pipe\\agente")
    );

    // Se guarda y se vuelve a leer igual, con nombres en español y sin la
    // contraseña del proxy.
    settings.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    for key in [
        "perfiles_red",
        "perfil_red",
        "detectar_red",
        "deteccion",
        "saltos",
    ] {
        assert!(text.contains(key), "falta «{key}» en {text}");
    }
    assert!(!text.contains("contrasena") && !text.contains("contraseña"));
    assert_eq!(Settings::load(&path), settings);

    // El perfil activo que ya no existe es como no tener ninguno.
    settings.net_profile = Some(Uuid::new_v4());
    assert!(active_of(&settings).is_none());
    assert_eq!(proxy_of(&settings).0.host, "proxy.viejo");
}

#[test]
fn a_settings_file_from_elsewhere_is_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let id = Uuid::new_v4();
    let mut profiles: Vec<NetProfile> = (0..MAX_PROFILES + 30)
        .map(|n| NetProfile::new(&format!("perfil {n}")))
        .collect();
    // Repetido y con textos enormes o de varias líneas.
    profiles.insert(
        0,
        NetProfile {
            id,
            name: format!("Oficina\n{}", "x".repeat(5000)),
            detect: Detect {
                domains: format!("corp\u{7}.empresa.com {}", "y".repeat(5000)),
                ..Default::default()
            },
            jumps: (0..40).map(|_| Uuid::new_v4()).collect(),
            ..Default::default()
        },
    );
    profiles.insert(
        1,
        NetProfile {
            id,
            ..NetProfile::new("repetido")
        },
    );
    let settings = Settings {
        net_profiles: profiles,
        ..Default::default()
    };
    settings.save(&path).unwrap();
    let read = Settings::load(&path);
    assert_eq!(read.net_profiles.len(), MAX_PROFILES);
    assert_eq!(read.net_profiles.iter().filter(|p| p.id == id).count(), 1);
    let first = &read.net_profiles[0];
    assert_eq!(first.name.chars().count(), MAX_NAME);
    assert!(first.name.starts_with("Oficina x"), "{}", first.name);
    assert_eq!(first.detect.domains.chars().count(), MAX_RULE);
    assert_eq!(first.jumps.len(), crate::model::MAX_JUMPS);
    // Un perfil sin nombre tiene igualmente algo que enseñar.
    assert_eq!(NetProfile::new("  ").title(), "Perfil sin nombre");
    assert_eq!(office().title(), "Oficina");
}
