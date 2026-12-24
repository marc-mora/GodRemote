use std::collections::HashMap;
use std::sync::Mutex;

use super::*;

/// Lo que contesta un servidor de mentira a una petición.
#[derive(Clone)]
pub enum Reply {
    /// Estos bytes, y cierra.
    Bytes(Vec<u8>),
    /// Estos bytes, y se queda callado sin cerrar.
    Stall(Vec<u8>),
    /// Estos bytes, y cierra; pero se lo piensa un rato.
    Late(Duration, Vec<u8>),
}

/// Unos cuantos servidores de mentira: por equipo y ruta, qué contestan.
#[derive(Clone)]
pub struct World {
    replies: Arc<Mutex<HashMap<String, Reply>>>,
    /// Lo que se ha pedido, por orden.
    pub asked: Arc<Mutex<Vec<String>>>,
    /// Lo que espera el cliente sin que llegue nada.
    idle: Duration,
}

impl Default for World {
    fn default() -> Self {
        Self {
            replies: Arc::default(),
            asked: Arc::default(),
            // (De sobra: solo se agota si el servidor se queda callado.)
            idle: Duration::from_secs(20),
        }
    }
}

impl World {
    /// Con un cliente que se cansa enseguida de esperar.
    fn impatient() -> Self {
        Self {
            idle: Duration::from_millis(200),
            ..Self::default()
        }
    }

    fn with(self, url: &str, reply: Reply) -> Self {
        self.set(url, reply);
        self
    }

    pub fn set(&self, url: &str, reply: Reply) {
        self.replies.lock().unwrap().insert(url.to_string(), reply);
    }

    pub fn client(self, host: &str) -> (Client, Arc<Mutex<Vec<String>>>) {
        let (asked, idle) = (self.asked.clone(), self.idle);
        let world = Arc::new(self);
        let client = Client {
            site: Site {
                host: host.to_string(),
                port: 443,
            },
            idle,
            dial: Arc::new(move |host, _port| -> Opening {
                let world = world.clone();
                Box::pin(async move {
                    let (ours, mut theirs) = tokio::io::duplex(64 * 1024);
                    tokio::spawn(async move {
                        let mut request = Vec::new();
                        let mut chunk = [0u8; 512];
                        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                            match theirs.read(&mut chunk).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => request.extend_from_slice(&chunk[..n]),
                            }
                        }
                        let request = String::from_utf8(request).unwrap();
                        let path = request.split_whitespace().nth(1).unwrap();
                        assert!(
                            request.contains(&format!("\r\nHost: {host}\r\n")),
                            "{request}"
                        );
                        let url = format!("{host}{path}");
                        world.asked.lock().unwrap().push(url.clone());
                        let missing = Reply::Bytes(b"HTTP/1.1 404 Not Found\r\n\r\n".to_vec());
                        let reply = world.replies.lock().unwrap().get(&url).cloned();
                        match reply.unwrap_or(missing) {
                            Reply::Bytes(bytes) => {
                                let _ = theirs.write_all(&bytes).await;
                            }
                            Reply::Stall(bytes) => {
                                let _ = theirs.write_all(&bytes).await;
                                std::future::pending::<()>().await;
                            }
                            Reply::Late(wait, bytes) => {
                                tokio::time::sleep(wait).await;
                                let _ = theirs.write_all(&bytes).await;
                            }
                        }
                    });
                    Ok(Box::new(ours) as Box<dyn Stream>)
                })
            }),
        };
        (client, asked)
    }
}

const ASSET: &str = "github.com/marc-mora/GodRemote/releases/download/v0.17.0/paquete.zip";
const STORE: &str = "release-assets.githubusercontent.com/una/ruta?sp=r&sig=x%2By";

pub fn sized(body: &[u8]) -> Reply {
    let mut out = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    Reply::Bytes(out)
}

fn redirect(to: &str) -> Reply {
    Reply::Bytes(
        format!("HTTP/1.1 302 Found\r\nContent-Length: 0\r\nLocation: {to}\r\n\r\n").into_bytes(),
    )
}

fn package(body: &[u8]) -> Package {
    Package {
        file: "paquete.zip".into(),
        size: body.len() as u64,
        sha256: sha256(body),
    }
}

/// Baja el paquete a una carpeta temporal y devuelve lo que quedó.
async fn download(client: &Client, package: &Package) -> Result<Vec<u8>, Failure> {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("paquete.part");
    client.package("0.17.0", package, &target, |_| {}).await?;
    Ok(std::fs::read(&target).unwrap())
}

#[tokio::test]
async fn it_follows_github_to_its_storage() {
    let body = b"los bytes del paquete".repeat(10_000);
    let world = World::default()
        .with(ASSET, redirect(&format!("https://{STORE}")))
        .with(STORE, sized(&body));
    let (client, asked) = world.client("github.com");
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("paquete.part");
    let seen = Mutex::new(vec![]);
    client
        .package("0.17.0", &package(&body), &target, |done| {
            seen.lock().unwrap().push(done);
        })
        .await
        .unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert_eq!(*asked.lock().unwrap(), [ASSET, STORE]);
    // El avance crece y acaba en el total.
    let seen = seen.into_inner().unwrap();
    assert!(seen.windows(2).all(|w| w[0] < w[1]), "{seen:?}");
    assert_eq!(seen.last(), Some(&(body.len() as u64)));
}

#[tokio::test]
async fn it_never_leaves_github() {
    for to in [
        "https://otro.sitio/paquete.zip",
        "https://github.com.otro.sitio/paquete.zip",
        "https://malogithubusercontent.com/paquete.zip",
        "https://githubusercontent.com/paquete.zip",
        "https://github.com@otro.sitio/paquete.zip",
        "https://github.com:8443/paquete.zip",
        "//otro.sitio/paquete.zip",
        "http://github.com/paquete.zip",
        "http://release-assets.githubusercontent.com/paquete.zip",
        "ftp://github.com/paquete.zip",
        "file:///etc/passwd",
        "paquete.zip",
        "",
    ] {
        let (client, asked) = World::default()
            .with(ASSET, redirect(to))
            .client("github.com");
        let failure = download(&client, &package(b"x")).await.unwrap_err();
        assert_eq!(failure.trouble, Trouble::Redirect, "{to:?}: {failure:?}");
        // Y a ese sitio no se le ha pedido nada.
        assert_eq!(asked.lock().unwrap().len(), 1, "{to:?}");
    }
    // Dentro de github.com, una ruta a secas vale.
    let (client, _) = World::default()
        .with(ASSET, redirect("/otra/ruta"))
        .with("github.com/otra/ruta", sized(b"hola"))
        .client("github.com");
    assert_eq!(download(&client, &package(b"hola")).await.unwrap(), b"hola");
    // Un círculo no se sigue para siempre.
    let (client, asked) = World::default()
        .with(ASSET, redirect(&format!("https://{ASSET}")))
        .client("github.com");
    let failure = download(&client, &package(b"x")).await.unwrap_err();
    assert_eq!(failure.trouble, Trouble::Redirect);
    assert_eq!(asked.lock().unwrap().len(), MAX_REDIRECTS + 1);
}

#[tokio::test]
async fn a_package_that_is_not_the_signed_one_is_refused() {
    let body = b"los bytes del paquete";
    let damaged = |reply: Reply| async move {
        let (client, _) = World::default().with(ASSET, reply).client("github.com");
        download(&client, &package(body)).await.unwrap_err()
    };
    // Con otro contenido del mismo largo: la suma.
    let failure = damaged(sized(b"los bytes del PAQUETE")).await;
    assert_eq!(failure.trouble, Trouble::Damaged, "{failure:?}");
    assert_eq!(failure.detail, "SHA-256");
    // Más corto o más largo de lo que dice la firma, y diciéndolo.
    for body in [&body[..10], &body.repeat(2)] {
        let failure = damaged(sized(body)).await;
        assert_eq!(failure.trouble, Trouble::Damaged, "{failure:?}");
    }
    // Más largo sin decirlo (sin largo, hasta que se cierre).
    let mut open = b"HTTP/1.1 200 OK\r\n\r\n".to_vec();
    open.extend_from_slice(&body.repeat(3));
    let failure = damaged(Reply::Bytes(open)).await;
    assert_eq!(failure.trouble, Trouble::Damaged, "{failure:?}");
    // Más corto sin decirlo.
    let mut open = b"HTTP/1.1 200 OK\r\n\r\n".to_vec();
    open.extend_from_slice(&body[..5]);
    let failure = damaged(Reply::Bytes(open)).await;
    assert_eq!(failure.trouble, Trouble::Damaged, "{failure:?}");
}

#[tokio::test]
async fn a_download_that_stops_is_told() {
    let head = b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\na medias".to_vec();
    let package = Package {
        size: 1000,
        ..package(b"")
    };
    // Se corta la conexión.
    let (client, _) = World::default()
        .with(ASSET, Reply::Bytes(head.clone()))
        .client("github.com");
    let failure = download(&client, &package).await.unwrap_err();
    assert_eq!(failure.trouble, Trouble::Cut, "{failure:?}");
    // Deja de llegar.
    let (client, _) = World::impatient()
        .with(ASSET, Reply::Stall(head))
        .client("github.com");
    let failure = download(&client, &package).await.unwrap_err();
    assert_eq!(
        failure.trouble,
        Trouble::Net(Reason::Timeout),
        "{failure:?}"
    );
    // No llega a contestar.
    let (mut client, _) = World::impatient()
        .with(ASSET, Reply::Stall(vec![]))
        .client("github.com");
    let failure = download(&client, &package).await.unwrap_err();
    assert_eq!(
        failure.trouble,
        Trouble::Net(Reason::Timeout),
        "{failure:?}"
    );
    // Ni siquiera acaba de abrirse la conexión.
    client.dial = Arc::new(|_, _| Box::pin(std::future::pending()));
    let failure = download(&client, &package).await.unwrap_err();
    assert_eq!(
        failure.trouble,
        Trouble::Net(Reason::Timeout),
        "{failure:?}"
    );
}

#[tokio::test]
async fn a_body_in_chunks_is_put_together() {
    let chunked = |body: &str| {
        Reply::Bytes(
            format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{body}").into_bytes(),
        )
    };
    let get = |reply: Reply| async move {
        let (client, _) = World::default().with(ASSET, reply).client("github.com");
        client.small("0.17.0", "paquete.zip", 100).await
    };
    let whole = "4\r\nhola\r\nA;algo=1\r\n, qué tal\r\n0\r\nX-Cola: 1\r\n\r\n";
    assert_eq!(
        get(chunked(whole)).await.unwrap(),
        "hola, qué tal".as_bytes()
    );
    assert_eq!(get(chunked("0\r\n\r\n")).await.unwrap(), b"");
    // Cortado, con un largo que no lo es, o que no acaba donde dice.
    for (body, trouble) in [
        ("4\r\nho", Trouble::Cut),
        ("4\r\nhola\r\n", Trouble::Cut),
        ("zz\r\nhola\r\n0\r\n\r\n", Trouble::Net(Reason::Answer)),
        ("-1\r\nhola\r\n0\r\n\r\n", Trouble::Net(Reason::Answer)),
        ("2\r\nhola\r\n0\r\n\r\n", Trouble::Net(Reason::Answer)),
    ] {
        let failure = get(chunked(body)).await.unwrap_err();
        assert_eq!(failure.trouble, trouble, "{body:?}: {failure:?}");
    }
}

#[tokio::test]
async fn small_files_stay_small_and_missing_ones_are_told() {
    let (client, _) = World::default()
        .with(ASSET, sized(&[b'x'; 101]))
        .client("github.com");
    // Demasiado grande.
    let failure = client
        .small("0.17.0", "paquete.zip", 100)
        .await
        .unwrap_err();
    assert_eq!(failure.trouble, Trouble::Net(Reason::Answer));
    assert_eq!(
        client
            .small("0.17.0", "paquete.zip", 101)
            .await
            .unwrap()
            .len(),
        101
    );
    // Uno que aún no se ha subido.
    let failure = client.small("0.17.0", "otro", 100).await.unwrap_err();
    assert_eq!(failure.trouble, Trouble::Missing);
    // Otra respuesta cualquiera: se dice cuál.
    for (reply, detail) in [
        ("HTTP/1.1 403 Forbidden\r\n\r\n", "HTTP/1.1 403 Forbidden"),
        ("SSH-2.0-OpenSSH_9.6\r\n\r\n", "una respuesta mal formada"),
        (
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip\r\n\r\n",
            "una respuesta mal formada",
        ),
        (
            "HTTP/1.1 200 OK\r\nContent-Length: muchos\r\n\r\n",
            "una respuesta mal formada",
        ),
    ] {
        let (client, _) = World::default()
            .with(ASSET, Reply::Bytes(reply.as_bytes().to_vec()))
            .client("github.com");
        let failure = client
            .small("0.17.0", "paquete.zip", 100)
            .await
            .unwrap_err();
        assert_eq!(failure.trouble, Trouble::Net(Reason::Answer), "{reply}");
        assert_eq!(failure.detail, detail);
    }
    // Una cabecera que no acaba nunca.
    let endless = format!("HTTP/1.1 200 OK\r\nX: {}", "x".repeat(2 * MAX_HEAD));
    let (client, _) = World::default()
        .with(ASSET, Reply::Bytes(endless.into_bytes()))
        .client("github.com");
    let failure = client
        .small("0.17.0", "paquete.zip", 100)
        .await
        .unwrap_err();
    assert_eq!(failure.detail, "una respuesta mal formada");
}

#[tokio::test]
async fn a_full_or_missing_folder_is_told() {
    let (client, _) = World::default()
        .with(ASSET, sized(b"hola"))
        .client("github.com");
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("no-existe").join("paquete.part");
    let failure = client
        .package("0.17.0", &package(b"hola"), &missing, |_| {})
        .await
        .unwrap_err();
    assert_eq!(failure.trouble, Trouble::Disk, "{failure:?}");
    // Un disco lleno, el de siempre de las pruebas.
    #[cfg(target_os = "linux")]
    {
        let full = Path::new("/dev/full");
        let failure = client
            .package("0.17.0", &package(b"hola"), full, |_| {})
            .await
            .unwrap_err();
        assert_eq!(failure.trouble, Trouble::Full, "{failure:?}");
    }
}

#[test]
fn a_test_server_only_leads_to_itself() {
    let site = Site {
        host: "localhost".into(),
        port: 4443,
    };
    let url = |text: &str| Url::parse(text).unwrap();
    assert!(site.allows(&url("https://localhost:4443/x")));
    assert!(!site.allows(&url("https://localhost/x")));
    assert!(!site.allows(&url("https://github.com/x")));
    // Y github.com no lleva nunca a este equipo.
    let github = Site {
        host: "github.com".into(),
        port: 443,
    };
    assert!(!github.allows(&url("https://localhost:4443/x")));
    assert!(github.allows(&url("https://GitHub.com/x")));
    assert!(github.allows(&url("https://objects.githubusercontent.com/x?y")));
    assert_eq!(url("https://a.b?c=1#d").path, "/?c=1");
}
