//! Lo que lleva la ventana de ajustes: sus categorías, los apartados de cada
//! una y con qué palabras se encuentra cada apartado en el buscador.
//!
//! Cada apartado ([`Item`]) se pinta en `settings_view` (una rama de
//! `item_ui`); aquí se dice en qué categoría va y qué textos lo encuentran:
//! los que se ven (títulos, casillas, botones), en el idioma en uso y en el
//! original en español, y unas palabras clave de más (sinónimos, en los dos
//! idiomas), sin distinguir mayúsculas ni tildes.
//!
//! Un ajuste nuevo va en el apartado más parecido (y sus textos, aquí), o en
//! un apartado nuevo: una variante de [`Item`], su categoría, sus textos y
//! su rama en `item_ui`.

use crate::i18n::{Lang, translate};
use crate::mark;

/// Las categorías de la columna de la izquierda, en su orden.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    General,
    Appearance,
    Terminal,
    Highlight,
    Keyboard,
    Connections,
    Desktop,
    Files,
    Vault,
    ServerBar,
    Menu,
    Sync,
    About,
}

impl Category {
    pub const ALL: [Category; 13] = [
        Category::General,
        Category::Appearance,
        Category::Terminal,
        Category::Highlight,
        Category::Keyboard,
        Category::Connections,
        Category::Desktop,
        Category::Files,
        Category::Vault,
        Category::ServerBar,
        Category::Menu,
        Category::Sync,
        Category::About,
    ];

    /// Nombre con el que se recuerda en los ajustes (no se traduce).
    pub fn id(self) -> &'static str {
        match self {
            Category::General => "general",
            Category::Appearance => "apariencia",
            Category::Terminal => "terminal",
            Category::Highlight => "resaltado",
            Category::Keyboard => "teclado",
            Category::Connections => "conexiones",
            Category::Desktop => "escritorio",
            Category::Files => "ficheros",
            Category::Vault => "baul",
            Category::ServerBar => "barra_servidor",
            Category::Menu => "menu",
            Category::Sync => "sincronizacion",
            Category::About => "acerca_de",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.id() == id)
    }

    pub fn icon(self) -> &'static str {
        match self {
            Category::General => "⚙",
            Category::Appearance => "🎨",
            Category::Terminal => "💻",
            Category::Highlight => "🖊",
            Category::Keyboard => "⌨",
            Category::Connections => "🔌",
            Category::Desktop => "🖥",
            Category::Files => "📂",
            Category::Vault => "🔐",
            Category::ServerBar => "📊",
            Category::Menu => "☰",
            Category::Sync => "🔄",
            Category::About => "ℹ",
        }
    }

    /// Su nombre (sin traducir: `tr` al pintarlo).
    pub fn label(self) -> &'static str {
        match self {
            Category::General => mark!("General"),
            Category::Appearance => mark!("Apariencia"),
            Category::Terminal => mark!("Terminal"),
            Category::Highlight => mark!("Resaltado y enlaces"),
            Category::Keyboard => mark!("Teclado y ratón"),
            Category::Connections => mark!("Conexiones"),
            Category::Desktop => mark!("Escritorio remoto y X11"),
            Category::Files => mark!("Ficheros y registros"),
            Category::Vault => mark!("Baúl y seguridad"),
            Category::ServerBar => mark!("Barra del servidor"),
            Category::Menu => mark!("Menú"),
            Category::Sync => mark!("Sincronización y copias"),
            Category::About => mark!("Acerca de"),
        }
    }

    /// Lo que lleva, al pasar el ratón por su nombre (sin traducir).
    pub fn hint(self) -> &'static str {
        match self {
            Category::General => {
                mark!("Idioma, arranque, confirmaciones, versiones nuevas y enlaces ssh://")
            }
            Category::Appearance => {
                mark!("Temas y letra, barra de título, pestañas y árbol de equipos")
            }
            Category::Terminal => mark!(
                "Shell de los terminales locales, portapapeles del servidor, marcas de las \
                 órdenes e imágenes"
            ),
            Category::Highlight => {
                mark!("Direcciones web y palabras resaltadas en los terminales")
            }
            Category::Keyboard => {
                mark!("Atajos de teclado, pegar con el botón derecho y seleccionar en el terminal")
            }
            Category::Connections => {
                mark!("Reconexión, keepalive, agente SSH y proxy de salida")
            }
            Category::Desktop => {
                mark!("Cliente RDP y servidor X para las aplicaciones gráficas que llegan por SSH")
            }
            Category::Files => {
                mark!("Editor de los ficheros remotos y registro de las sesiones")
            }
            Category::Vault => {
                mark!("Bloqueo del baúl, desbloqueo con el sistema y Bitwarden")
            }
            Category::ServerBar => mark!("La barra de información bajo los terminales SSH"),
            Category::Menu => mark!("Organizar los botones de la barra de arriba"),
            Category::Sync => mark!(
                "Importar equipos, copias de seguridad, sincronización entre tus equipos y \
                 carpetas compartidas"
            ),
            Category::About => mark!("Versión, licencia y buscar actualizaciones"),
        }
    }

    /// Sus apartados que se ofrecen en este sistema, en orden.
    pub fn items(self) -> impl Iterator<Item = Item> {
        Item::ALL
            .into_iter()
            .filter(move |item| item.category() == self && item.available())
    }
}

/// Un apartado de la ventana: uno o varios ajustes que van juntos y se
/// enseñan (o se esconden al buscar) a la vez.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Item {
    Language,
    Startup,
    Protections,
    Presentation,
    SystemNotices,
    CrashReports,
    Updates,
    Links,
    Themes,
    TitleBar,
    Tabs,
    Tree,
    LocalShell,
    Integration,
    Images,
    Highlight,
    Keyboard,
    Connection,
    Proxy,
    NetProfiles,
    Browser,
    Rdp,
    X11,
    Editor,
    Follow,
    CopyTasks,
    Log,
    VaultLock,
    OsUnlock,
    Bitwarden,
    ServerBar,
    Menu,
    Transfer,
    Sync,
    Shares,
    About,
}

impl Item {
    /// Todos, en el orden en que se pintan dentro de su categoría.
    pub const ALL: [Item; 36] = [
        Item::Language,
        Item::Startup,
        Item::Protections,
        Item::Presentation,
        Item::SystemNotices,
        Item::CrashReports,
        Item::Updates,
        Item::Links,
        Item::Themes,
        Item::TitleBar,
        Item::Tabs,
        Item::Tree,
        Item::LocalShell,
        Item::Integration,
        Item::Images,
        Item::Highlight,
        Item::Keyboard,
        Item::Connection,
        Item::Proxy,
        Item::NetProfiles,
        Item::Browser,
        Item::Rdp,
        Item::X11,
        Item::Editor,
        Item::Follow,
        Item::CopyTasks,
        Item::Log,
        Item::VaultLock,
        Item::OsUnlock,
        Item::Bitwarden,
        Item::ServerBar,
        Item::Menu,
        Item::Transfer,
        Item::Sync,
        Item::Shares,
        Item::About,
    ];

    pub fn category(self) -> Category {
        match self {
            Item::Language
            | Item::Startup
            | Item::Protections
            | Item::Presentation
            | Item::SystemNotices
            | Item::CrashReports
            | Item::Updates
            | Item::Links => Category::General,
            Item::Themes | Item::TitleBar | Item::Tabs | Item::Tree => Category::Appearance,
            Item::LocalShell | Item::Integration | Item::Images => Category::Terminal,
            Item::Highlight => Category::Highlight,
            Item::Keyboard => Category::Keyboard,
            Item::Connection | Item::Proxy | Item::NetProfiles | Item::Browser => {
                Category::Connections
            }
            Item::Rdp | Item::X11 => Category::Desktop,
            Item::Editor | Item::Follow | Item::CopyTasks | Item::Log => Category::Files,
            Item::VaultLock | Item::OsUnlock | Item::Bitwarden => Category::Vault,
            Item::ServerBar => Category::ServerBar,
            Item::Menu => Category::Menu,
            Item::Transfer | Item::Sync | Item::Shares => Category::Sync,
            Item::About => Category::About,
        }
    }

    /// Se ofrece en este sistema (la barra de título integrada no está en
    /// macOS).
    pub fn available(self) -> bool {
        match self {
            Item::TitleBar => crate::ui::titlebar::AVAILABLE,
            _ => true,
        }
    }

    /// Empieza un apartado nuevo (con una raya delante); si no, sigue al de
    /// antes, con un poco de aire.
    pub fn starts_section(self) -> bool {
        !matches!(
            self,
            Item::Startup | Item::OsUnlock | Item::Sync | Item::Shares
        )
    }

    /// Los textos que se ven en él (sin traducir), los que más dicen:
    /// títulos, casillas y botones.
    fn texts(self) -> &'static [&'static str] {
        match self {
            Item::Language => &[mark!("Idioma"), mark!("Automático (el del sistema)")],
            Item::Startup => &[mark!(
                "Al arrancar, reabrir las pestañas que había al cerrar"
            )],
            Item::Protections => &[
                mark!("Protecciones"),
                mark!("Preguntar antes de pegar varias líneas en un terminal"),
                mark!("Preguntar antes de cerrar pestañas con sesiones conectadas"),
            ],
            Item::Presentation => &[
                mark!("Modo presentación"),
                mark!("Tapar los nombres de los equipos, los usuarios y las direcciones"),
            ],
            Item::SystemNotices => &[
                mark!("Avisos del sistema operativo"),
                mark!("Avisar también fuera de la ventana, con el escritorio"),
                mark!("Solo cuando la ventana de GodRemote no está delante"),
                mark!("🔔 Probar el aviso"),
            ],
            Item::CrashReports => &[mark!("Informes de fallo"), mark!("📂 Abrir la carpeta")],
            Item::Updates => &[
                mark!("Actualizaciones"),
                mark!("Avisar cuando haya una versión nueva"),
                mark!("Descargarla e instalarla sola"),
                mark!("Comprobar ahora"),
            ],
            Item::Links => &[
                mark!("Enlaces ssh://, sftp://… y línea de órdenes"),
                mark!("Abrir los enlaces en la ventana que ya esté abierta"),
                mark!("Usar GodRemote para los enlaces ssh://, sftp://…"),
            ],
            Item::Themes => &[mark!("Temas y letra"), mark!("🎨 Temas…")],
            Item::TitleBar => &[mark!("Barra de título integrada")],
            Item::Tabs => &[
                mark!("Pestañas"),
                mark!("Destacar las pestañas de terminal con salida nueva sin ver"),
            ],
            Item::Tree => &[
                mark!("Árbol de equipos"),
                mark!("Marcar en el árbol el protocolo y los equipos que conectan por salto"),
            ],
            Item::LocalShell => &[
                mark!("Terminal local"),
                mark!("Shell"),
                mark!("La habitual del sistema"),
            ],
            Item::Integration => &[
                mark!("Terminal: portapapeles del servidor y órdenes"),
                mark!("Portapapeles desde el servidor (OSC 52)"),
                mark!("Marcar en el margen cómo terminó cada orden"),
            ],
            Item::Images => &[
                mark!("Terminal: imágenes"),
                mark!("Mostrar imágenes en el terminal (sixel, kitty, iTerm2)"),
            ],
            Item::Highlight => &[
                mark!("Terminal: enlaces y palabras resaltadas"),
                mark!("Reconocer las direcciones web"),
                super::sections::LINK_CLICK,
                mark!("Resaltar con su color lo que digan estas reglas"),
                mark!("Direcciones IP"),
                mark!("Direcciones MAC"),
                mark!("Expresión regular"),
                mark!("Probar con"),
            ],
            Item::Keyboard => &[
                mark!("Teclado"),
                mark!("Atajos de la aplicación (paleta de órdenes y pestañas)"),
                mark!("Atajos de teclado"),
                mark!("El botón derecho pega en el terminal"),
                mark!("Copiar al seleccionar en el terminal"),
                mark!("Caracteres de palabra (doble clic)"),
                mark!("Tecla Opción (macOS)"),
            ],
            Item::Connection => &[
                mark!("Conexión"),
                mark!(
                    "Reconectar los terminales y las pestañas SFTP que pierdan la conexión, hasta"
                ),
                mark!(" intentos"),
                mark!("Mantener viva la conexión: cada"),
                mark!("Agente SSH"),
                mark!("Ruta del agente SSH"),
            ],
            Item::Proxy => &[
                mark!("Proxy de salida"),
                mark!("Sin proxy para"),
                mark!("Usuario"),
                mark!("Contraseña"),
            ],
            Item::NetProfiles => &[
                mark!("Perfiles de red"),
                mark!("Perfil activo"),
                mark!("Elegir el perfil solo, según lo que se vea de este equipo"),
                mark!("🌐 Perfiles de red…"),
            ],
            Item::Browser => &[
                mark!("Navegador tunelizado"),
                mark!("Navegador"),
                mark!("el que se encuentre"),
                mark!("Comprobar"),
                mark!("Ventana limpia, sin barra de direcciones"),
                mark!("🗑 Borrar los perfiles guardados"),
            ],
            Item::Rdp => &[
                mark!("Escritorio remoto (RDP) y librería SSH"),
                mark!("Usar el cliente RDP integrado (en una pestaña)"),
                mark!("Distribución de teclado para RDP:"),
                mark!("Edición completa"),
                mark!("Edición SSH reforzada"),
            ],
            Item::X11 => &[
                mark!("Aplicaciones gráficas (X11)"),
                mark!("Servidor X integrado de GodRemote"),
                mark!("Servidor X del sistema (el escritorio de Linux, VcXsrv, Xming, XQuartz…)"),
                mark!("Aceptar también programas de este equipo"),
            ],
            Item::Editor => &[mark!("Editor de los ficheros remotos")],
            Item::Follow => &[
                mark!("Seguir ficheros"),
                mark!("Líneas que se guardan de cada fichero seguido"),
            ],
            Item::CopyTasks => &[
                mark!("Copias programadas de carpetas"),
                mark!("🕘 Copias programadas…"),
            ],
            Item::Log => &[
                mark!("Registro de sesiones"),
                mark!("Guardar siempre en un fichero lo que muestran los terminales"),
                mark!("Anteponer la hora a cada línea"),
                mark!("Grabar siempre las sesiones con sus tiempos, para reproducirlas (.cast)"),
            ],
            Item::VaultLock => &[
                mark!("Bloqueo del baúl"),
                mark!("Bloquear el baúl tras"),
                mark!("Bloquear el baúl solo al cerrar GodRemote"),
            ],
            Item::OsUnlock => &[crate::os_unlock::PLATFORM.option],
            Item::Bitwarden => &[mark!("Herramienta bw")],
            Item::ServerBar => &[
                mark!("Barra de información del servidor"),
                mark!("Mostrarla bajo los terminales SSH"),
                mark!("Elegir qué muestra…"),
            ],
            Item::Menu => &[mark!("Menú"), mark!("Organizar la barra de arriba")],
            Item::Transfer => &[
                mark!("Importar y copias de seguridad"),
                mark!("Importar equipos o hacer una copia…"),
            ],
            Item::Sync => &[mark!("Sincronización entre mis equipos…")],
            Item::Shares => &[mark!("Carpetas compartidas con compañeros…")],
            Item::About => &[
                mark!("Acerca de GodRemote"),
                mark!("✨ Novedades de esta versión"),
                mark!("Creado por"),
                mark!("Licencia"),
                mark!("Página del proyecto"),
                mark!("Descargas"),
                mark!("Actualizaciones"),
                mark!("Buscar actualizaciones"),
            ],
        }
    }

    /// Textos que se ven en él y que vienen de otra parte (los nombres de
    /// los atajos).
    fn more_texts(self) -> Vec<&'static str> {
        match self {
            Item::Keyboard => crate::keymap::Action::ALL
                .into_iter()
                .map(|action| action.label())
                .collect(),
            Item::SystemNotices => crate::system_notice::Event::ALL
                .into_iter()
                .map(|event| event.label())
                .collect(),
            _ => vec![],
        }
    }

    /// Palabras de más con las que también se encuentra: sinónimos y lo
    /// que se buscaría en uno y otro idioma. (No se traducen.)
    fn keywords(self) -> &'static str {
        match self {
            Item::Language => "idioma lengua español castellano inglés language english spanish",
            Item::Startup => {
                "arranque inicio empezar restaurar sesiones espacio de trabajo startup launch \
                 restore session workspace tabs"
            }
            Item::Protections => {
                "confirmar confirmación pegar pegado cerrar salir aviso seguridad confirm \
                 paste close quit exit warning safety"
            }
            Item::Presentation => {
                "presentación presentar reunión compartir pantalla grabar vídeo captura tapar \
                 ocultar anonimizar nombres usuarios direcciones ip privacidad demo \
                 presentation meeting screen share record video screenshot hide mask anonymize \
                 names users addresses privacy demo"
            }
            Item::SystemNotices => {
                "aviso avisos notificación notificaciones escritorio sistema operativo foco \
                 campana notify-send burbuja globo notice notices notification desktop system \
                 focus toast balloon"
            }
            Item::CrashReports => {
                "informe informes fallo fallos caída cierre inesperado pánico error traza \
                 depurar crash report panic backtrace diagnose"
            }
            Item::Updates => {
                "actualizar actualización versión nueva novedades github descargar instalar \
                 automática sola update new version release check download install auto"
            }
            Item::Links => {
                "enlace url protocolo navegador una sola ventana línea de órdenes consola \
                 link handler browser single window command line cli"
            }
            Item::Themes => {
                "tema colores color oscuro claro automático modo fuente letra tipografía \
                 tamaño aspecto apariencia theme colors dark light mode font typeface size \
                 zoom look appearance"
            }
            Item::TitleBar => {
                "barra de título ventana decoraciones marco minimizar maximizar cerrar \
                 titlebar title bar window decorations frame minimize maximize"
            }
            Item::Tabs => "pestaña actividad salida campana aviso tab activity output bell",
            Item::Tree => {
                "árbol marcas etiquetas protocolo salto bastión carpetas tree marks labels \
                 protocol jump host folders"
            }
            Item::LocalShell => "shell consola local bash zsh fish powershell pwsh cmd wsl console",
            Item::Integration => {
                "portapapeles copiar osc 52 osc 133 indicador prompt marcas resultado orden \
                 clipboard copy marks result command"
            }
            Item::Images => "imagen imágenes sixel kitty iterm2 gráficos image images graphics",
            Item::Highlight => {
                "resaltado resaltar colores color paleta palabras reglas enlaces web url clic \
                 abrir navegador errores avisos dirección ip ipv4 ipv6 mac regex regexp expresión \
                 patrón plantilla uuid fecha highlight highlighting colors words rules links click \
                 open browser address pattern template"
            }
            Item::Keyboard => {
                "atajo atajos tecla teclas combinación ratón clic pegar copiar seleccionar \
                 selección palabra opción alt altgr meta mac macos shortcut shortcuts key keys \
                 keyboard mouse click paste copy select selection word option"
            }
            Item::Connection => {
                "reconectar reconexión reintentos caída keepalive inactividad cortafuegos \
                 agente ssh-agent pageant 1password keepassxc socket claves reconnect retry \
                 dropped idle firewall agent keys"
            }
            Item::Proxy => {
                "proxy socks socks5 http salida red contraseña excepciones network password \
                 exceptions bypass"
            }
            Item::NetProfiles => {
                "perfil perfiles red redes oficina casa vpn sitio lugar netskope proxy salto \
                 saltos agente deteccion detectar wifi inalambrica dominio dns network profile \
                 profiles office home location detect jump agent domain wireless"
            }
            Item::Browser => {
                "navegador chromium chrome edge brave web proxmox cockpit socks socks5 túnel \
                 dinámico localhost perfil perfiles cookies burp borrar huérfanos browser \
                 tunnel dynamic profile profiles proxy delete orphan"
            }
            Item::Rdp => {
                "rdp escritorio remoto mstsc freerdp teclado distribución russh librería \
                 edición reforzada remote desktop keyboard layout library edition hardened"
            }
            Item::X11 => {
                "x11 servidor x display vcxsrv xming xquartz gráficas ventanas aplicaciones \
                 x server graphical apps windows gui"
            }
            Item::Editor => {
                "sftp ftp editor editar fichero ficheros archivo programa notepad code vim \
                 edit file files program"
            }
            Item::Follow => {
                "seguir seguimiento tail cola líneas filtro pausa bitácora follow lines \
                 filter pause"
            }
            Item::CopyTasks => {
                "copia copias programada programadas sincronizar sincronización carpeta \
                 periódica nocturna respaldo scheduled copy backup sync folder"
            }
            Item::Log => {
                "registro registros log logs grabar grabación grabaciones asciinema cast \
                 carpeta hora fichero record recording folder timestamp file"
            }
            Item::VaultLock => {
                "baúl bloqueo bloquear contraseña contraseñas seguridad minutos inactividad \
                 keepass vault lock password passwords security idle minutes"
            }
            Item::OsUnlock => {
                "baúl desbloquear desbloqueo sistema windows hello touch id llavero huella \
                 contraseña maestra vault unlock system keychain keyring fingerprint master \
                 password"
            }
            Item::Bitwarden => {
                "bitwarden bw vaultwarden gestor de contraseñas contraseña password manager \
                 passwords"
            }
            Item::ServerBar => {
                "barra servidor información cpu memoria disco discos carga red uptime \
                 server bar info memory disk load network"
            }
            Item::Menu => {
                "menú barra superior barra de arriba botones grupos ocultar orden menu \
                 toolbar top bar buttons groups hide order"
            }
            Item::Transfer => {
                "importar exportar copia copias de seguridad restaurar openssh putty \
                 mobaxterm import export backup restore"
            }
            Item::Sync => {
                "sincronizar sincronización dropbox syncthing nube carpeta cifrada sync \
                 cloud folder encrypted"
            }
            Item::Shares => {
                "compartir compartidas compañeros publicar equipo share shared team \
                 colleagues publish"
            }
            Item::About => {
                "acerca de versión licencia gpl autor creador actualizar actualizaciones \
                 descargas edición novedades cambios mejoras about version license author \
                 updates downloads edition changes changelog"
            }
        }
    }

    /// Las palabras con las que se encuentra en `lang` (y en el original en
    /// español), ya normalizadas.
    fn haystack(self, lang: Lang) -> Vec<String> {
        let mut texts: Vec<&str> = self.texts().to_vec();
        texts.extend(self.more_texts());
        texts.push(self.category().label());
        let mut out = words(self.keywords());
        for text in texts {
            out.extend(words(translate(lang, text)));
            out.extend(words(text));
        }
        out.sort();
        out.dedup();
        out
    }
}

/// Un texto sin mayúsculas ni tildes, para comparar.
pub fn normalize(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

/// Las palabras de un texto, normalizadas: lo que queda entre los
/// espacios y los signos («ssh://» es «ssh»; «(OSC 52)», «osc» y «52»).
pub fn words(text: &str) -> Vec<String> {
    normalize(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

/// Lo escrito en el buscador: cada palabra tiene que ser el principio de
/// una palabra del apartado («tema» encuentra «temas», pero no «sistema»).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Search {
    words: Vec<String>,
}

impl Search {
    /// `None` si no hay nada que buscar.
    pub fn new(query: &str) -> Option<Self> {
        let words = words(query);
        (!words.is_empty()).then_some(Self { words })
    }

    /// Si el apartado coincide, con los textos en `lang`.
    pub fn matches_in(&self, item: Item, lang: Lang) -> bool {
        let haystack = item.haystack(lang);
        self.words.iter().all(|word| {
            haystack
                .iter()
                .any(|known| known.starts_with(word.as_str()))
        })
    }

    /// Si el apartado coincide, en el idioma en uso.
    pub fn matches(&self, item: Item) -> bool {
        self.matches_in(item, crate::i18n::current())
    }

    /// Los apartados de una categoría que coinciden.
    pub fn found(&self, category: Category) -> Vec<Item> {
        category
            .items()
            .filter(|item| self.matches(*item))
            .collect()
    }
}
