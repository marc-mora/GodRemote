//! Temas: todos los colores, tamaños de letra y formas de la aplicación.
//!
//! Un tema es un fichero JSON legible. Se puede exportar el tema base,
//! modificarlo con cualquier editor y volver a importarlo, o editarlo desde
//! la propia aplicación.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use anyhow::{Context, Result, anyhow, bail};
use egui::Color32;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::backdrop::Backdrop;
use crate::i18n::tr;
use crate::monitor::ServerBar;
use crate::{mark, trf};

/// Color RGB que se guarda como `"#rrggbb"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub [u8; 3]);

impl Rgb {
    pub const fn hex(value: u32) -> Self {
        Rgb([(value >> 16) as u8, (value >> 8) as u8, value as u8])
    }

    pub fn color32(self) -> Color32 {
        Color32::from_rgb(self.0[0], self.0[1], self.0[2])
    }

    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0[0], self.0[1], self.0[2])
    }

    /// Acepta `#rrggbb`, `rrggbb` y la forma corta `#rgb`.
    pub fn parse(text: &str) -> Option<Self> {
        let t = text.trim().trim_start_matches('#');
        if !t.is_ascii() {
            return None;
        }
        match t.len() {
            6 => {
                let v = u32::from_str_radix(t, 16).ok()?;
                Some(Rgb::hex(v))
            }
            3 => {
                let mut out = [0u8; 3];
                for (i, c) in t.chars().enumerate() {
                    let d = c.to_digit(16)? as u8;
                    out[i] = d * 17;
                }
                Some(Rgb(out))
            }
            _ => None,
        }
    }
}

impl Serialize for Rgb {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Rgb::parse(&text).ok_or_else(|| {
            serde::de::Error::custom(trf!(
                "color no válido «{text}» (se espera #rrggbb, por ejemplo #1e90ff)",
                text
            ))
        })
    }
}

/// Colores de la interfaz.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiColors {
    /// Fondo de los paneles.
    #[serde(rename = "fondo")]
    pub background: Rgb,
    /// Fondo de ventanas, menús y diálogos.
    #[serde(rename = "fondo_ventana")]
    pub window: Rgb,
    /// Fondo de los campos de texto.
    #[serde(rename = "fondo_campo")]
    pub field: Rgb,
    /// Fondo alterno (filas resaltadas, zonas secundarias).
    #[serde(rename = "fondo_alterno")]
    pub alternate: Rgb,
    #[serde(rename = "texto")]
    pub text: Rgb,
    /// Texto secundario (pistas, detalles).
    #[serde(rename = "texto_tenue")]
    pub text_weak: Rgb,
    /// Texto de títulos y elementos activos.
    #[serde(rename = "texto_destacado")]
    pub text_strong: Rgb,
    /// Color de selección y de la pestaña activa.
    #[serde(rename = "acento")]
    pub accent: Rgb,
    #[serde(rename = "texto_sobre_acento")]
    pub on_accent: Rgb,
    #[serde(rename = "boton")]
    pub button: Rgb,
    #[serde(rename = "boton_encima")]
    pub button_hover: Rgb,
    #[serde(rename = "boton_pulsado")]
    pub button_active: Rgb,
    #[serde(rename = "borde")]
    pub border: Rgb,
    #[serde(rename = "enlace")]
    pub link: Rgb,
    /// Estado correcto (conectado, completado).
    #[serde(rename = "correcto")]
    pub ok: Rgb,
    #[serde(rename = "aviso")]
    pub warn: Rgb,
    #[serde(rename = "error")]
    pub error: Rgb,
}

impl UiColors {
    /// Referencias mutables a todos los colores con su nombre visible (en
    /// español: quien lo pinte lo traduce con `tr`).
    pub fn fields_mut(&mut self) -> [(&'static str, &mut Rgb); 17] {
        [
            (mark!("Fondo"), &mut self.background),
            (mark!("Fondo de ventanas y menús"), &mut self.window),
            (mark!("Fondo de campos de texto"), &mut self.field),
            (mark!("Fondo alterno"), &mut self.alternate),
            (mark!("Texto"), &mut self.text),
            (mark!("Texto tenue"), &mut self.text_weak),
            (mark!("Texto destacado"), &mut self.text_strong),
            (mark!("Acento (selección)"), &mut self.accent),
            (mark!("Texto sobre el acento"), &mut self.on_accent),
            (mark!("Botón"), &mut self.button),
            (mark!("Botón (ratón encima)"), &mut self.button_hover),
            (mark!("Botón (pulsado)"), &mut self.button_active),
            (mark!("Bordes"), &mut self.border),
            (mark!("Enlaces"), &mut self.link),
            (mark!("Correcto"), &mut self.ok),
            (mark!("Aviso"), &mut self.warn),
            (mark!("Error"), &mut self.error),
        ]
    }
}

impl TerminalColors {
    /// Colores básicos del terminal (sin la paleta ANSI), con su nombre
    /// visible (en español: quien lo pinte lo traduce con `tr`).
    pub fn fields_mut(&mut self) -> [(&'static str, &mut Rgb); 5] {
        [
            (mark!("Texto"), &mut self.foreground),
            (mark!("Fondo"), &mut self.background),
            (mark!("Cursor"), &mut self.cursor),
            (mark!("Fondo de la selección"), &mut self.selection_bg),
            (mark!("Texto de la selección"), &mut self.selection_fg),
        ]
    }
}

/// Los 16 colores ANSI del terminal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AnsiColors {
    #[serde(rename = "negro")]
    pub black: Rgb,
    #[serde(rename = "rojo")]
    pub red: Rgb,
    #[serde(rename = "verde")]
    pub green: Rgb,
    #[serde(rename = "amarillo")]
    pub yellow: Rgb,
    #[serde(rename = "azul")]
    pub blue: Rgb,
    #[serde(rename = "magenta")]
    pub magenta: Rgb,
    #[serde(rename = "cian")]
    pub cyan: Rgb,
    #[serde(rename = "blanco")]
    pub white: Rgb,
    #[serde(rename = "negro_brillante")]
    pub bright_black: Rgb,
    #[serde(rename = "rojo_brillante")]
    pub bright_red: Rgb,
    #[serde(rename = "verde_brillante")]
    pub bright_green: Rgb,
    #[serde(rename = "amarillo_brillante")]
    pub bright_yellow: Rgb,
    #[serde(rename = "azul_brillante")]
    pub bright_blue: Rgb,
    #[serde(rename = "magenta_brillante")]
    pub bright_magenta: Rgb,
    #[serde(rename = "cian_brillante")]
    pub bright_cyan: Rgb,
    #[serde(rename = "blanco_brillante")]
    pub bright_white: Rgb,
}

impl AnsiColors {
    pub fn to_array(&self) -> [Rgb; 16] {
        [
            self.black,
            self.red,
            self.green,
            self.yellow,
            self.blue,
            self.magenta,
            self.cyan,
            self.white,
            self.bright_black,
            self.bright_red,
            self.bright_green,
            self.bright_yellow,
            self.bright_blue,
            self.bright_magenta,
            self.bright_cyan,
            self.bright_white,
        ]
    }

    /// Referencias mutables a los 16 colores con su nombre visible (en
    /// español: quien lo pinte lo traduce con `tr`).
    pub fn fields_mut(&mut self) -> [(&'static str, &mut Rgb); 16] {
        [
            (mark!("Negro"), &mut self.black),
            (mark!("Rojo"), &mut self.red),
            (mark!("Verde"), &mut self.green),
            (mark!("Amarillo"), &mut self.yellow),
            (mark!("Azul"), &mut self.blue),
            (mark!("Magenta"), &mut self.magenta),
            (mark!("Cian"), &mut self.cyan),
            (mark!("Blanco"), &mut self.white),
            (mark!("Negro brillante"), &mut self.bright_black),
            (mark!("Rojo brillante"), &mut self.bright_red),
            (mark!("Verde brillante"), &mut self.bright_green),
            (mark!("Amarillo brillante"), &mut self.bright_yellow),
            (mark!("Azul brillante"), &mut self.bright_blue),
            (mark!("Magenta brillante"), &mut self.bright_magenta),
            (mark!("Cian brillante"), &mut self.bright_cyan),
            (mark!("Blanco brillante"), &mut self.bright_white),
        ]
    }
}

/// Colores del terminal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TerminalColors {
    #[serde(rename = "texto")]
    pub foreground: Rgb,
    #[serde(rename = "fondo")]
    pub background: Rgb,
    pub cursor: Rgb,
    #[serde(rename = "seleccion_fondo")]
    pub selection_bg: Rgb,
    #[serde(rename = "seleccion_texto")]
    pub selection_fg: Rgb,
    pub ansi: AnsiColors,
}

/// Valor «automático» de las medidas que se derivan de otras: los temas
/// guardados antes de que existieran conservan así su aspecto.
fn auto() -> f32 {
    -1.0
}

/// Tamaños de letra, en puntos.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FontSizes {
    #[serde(rename = "interfaz")]
    pub ui: f32,
    pub terminal: f32,
    /// Títulos de ventanas y secciones.
    #[serde(rename = "titulos", default = "auto")]
    pub heading: f32,
    /// Texto pequeño (detalles, pistas).
    #[serde(rename = "pequena", default = "auto")]
    pub small: f32,
    /// Texto de los botones.
    #[serde(rename = "botones", default = "auto")]
    pub button: f32,
    /// Barra de información del servidor, bajo el terminal.
    #[serde(rename = "barra_servidor", default = "auto")]
    pub server_bar: f32,
    /// Alto de las líneas del terminal respecto al de la letra (1 = normal).
    #[serde(rename = "interlineado_terminal")]
    pub terminal_line_height: f32,
    /// Píxeles añadidos entre las letras del terminal.
    #[serde(rename = "separacion_letras_terminal")]
    pub terminal_letter_spacing: f32,
    /// Píxeles añadidos entre las líneas de los textos de la interfaz.
    #[serde(rename = "interlineado_interfaz")]
    pub ui_line_spacing: f32,
    /// Tipo de letra de la interfaz: nombre de una familia instalada o ruta
    /// de un fichero `.ttf`/`.otf`. Vacío = la letra integrada.
    #[serde(rename = "fuente_interfaz")]
    pub ui_family: String,
    /// Tipo de letra del terminal (conviene que sea de ancho fijo).
    #[serde(rename = "fuente_terminal")]
    pub terminal_family: String,
}

/// Forma y separaciones de los elementos.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Shape {
    /// Radio de las esquinas de botones, campos y ventanas.
    #[serde(rename = "redondeo")]
    pub rounding: f32,
    /// Separación horizontal entre elementos.
    #[serde(rename = "espaciado")]
    pub spacing: f32,
    /// Separación vertical entre elementos (filas, botones apilados).
    #[serde(rename = "separacion_vertical", default = "auto")]
    pub spacing_y: f32,
    /// Relleno de los botones a izquierda y derecha del texto.
    #[serde(rename = "relleno_botones_horizontal", default = "auto")]
    pub button_padding_x: f32,
    /// Relleno de los botones por encima y por debajo del texto.
    #[serde(rename = "relleno_botones_vertical", default = "auto")]
    pub button_padding_y: f32,
    /// Alto mínimo de filas, botones y campos.
    #[serde(rename = "altura_filas")]
    pub row_height: f32,
    /// Margen interior de ventanas y diálogos.
    #[serde(rename = "margen_ventanas")]
    pub window_margin: f32,
    /// Margen interior de los menús.
    #[serde(rename = "margen_menus")]
    pub menu_margin: f32,
    /// Sangría de los elementos anidados (árbol de equipos, secciones).
    #[serde(rename = "sangria")]
    pub indent: f32,
    /// Ancho de las barras de desplazamiento.
    #[serde(rename = "ancho_barra_desplazamiento")]
    pub scroll_bar: f32,
    /// Grosor de los bordes.
    #[serde(rename = "grosor_bordes")]
    pub border: f32,
    /// Margen entre el borde del terminal y su texto.
    #[serde(rename = "margen_terminal")]
    pub terminal_padding: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Theme {
    #[serde(rename = "nombre")]
    pub name: String,
    /// `true` para temas de fondo oscuro (afecta a sombras y contrastes).
    #[serde(rename = "oscuro")]
    pub dark: bool,
    #[serde(rename = "interfaz")]
    pub ui: UiColors,
    pub terminal: TerminalColors,
    #[serde(rename = "letra")]
    pub fonts: FontSizes,
    #[serde(rename = "forma")]
    pub shape: Shape,
    /// Texto, arte ASCII o imagen que se dibuja bajo el texto del terminal.
    #[serde(rename = "fondo_terminal")]
    pub backdrop: Backdrop,
}

// Los valores que falten en un fichero se toman del tema base.
impl Default for Theme {
    fn default() -> Self {
        Theme::base()
    }
}

impl Default for UiColors {
    fn default() -> Self {
        Theme::base().ui
    }
}

impl Default for TerminalColors {
    fn default() -> Self {
        Theme::base().terminal
    }
}

impl Default for AnsiColors {
    fn default() -> Self {
        Theme::base().terminal.ansi
    }
}

impl Default for FontSizes {
    fn default() -> Self {
        Self {
            ui: 14.0,
            terminal: 14.0,
            heading: 20.0,
            small: 10.5,
            button: 14.0,
            server_bar: 12.0,
            terminal_line_height: 1.0,
            terminal_letter_spacing: 0.0,
            ui_line_spacing: 0.0,
            ui_family: String::new(),
            terminal_family: String::new(),
        }
    }
}

impl Default for Shape {
    fn default() -> Self {
        Self {
            rounding: 4.0,
            spacing: 8.0,
            spacing_y: 4.0,
            button_padding_x: 8.0,
            button_padding_y: 2.0,
            row_height: 18.0,
            window_margin: 6.0,
            menu_margin: 6.0,
            indent: 18.0,
            scroll_bar: 6.0,
            border: 1.0,
            terminal_padding: 4.0,
        }
    }
}

pub const BASE_NAME: &str = "GodRemote Oscuro";

/// El tema claro que viene con la aplicación.
pub const LIGHT_NAME: &str = "GodRemote Claro";

impl Theme {
    /// Tema base (oscuro). Es el que se exporta como punto de partida.
    pub fn base() -> Self {
        let h = Rgb::hex;
        Theme {
            name: BASE_NAME.into(),
            dark: true,
            ui: UiColors {
                background: h(0x1b1b1b),
                window: h(0x222222),
                field: h(0x0f0f0f),
                alternate: h(0x262626),
                text: h(0xc4c4c4),
                text_weak: h(0x8a8a8a),
                text_strong: h(0xffffff),
                accent: h(0x005c80),
                on_accent: h(0xffffff),
                button: h(0x3c3c3c),
                button_hover: h(0x4a4a4a),
                button_active: h(0x575757),
                border: h(0x3c3c3c),
                link: h(0x5aaaff),
                ok: h(0x8cc06b),
                warn: h(0xe6c547),
                error: h(0xff5c5c),
            },
            terminal: TerminalColors {
                foreground: h(0xd4d7dd),
                background: h(0x121418),
                cursor: h(0xdcdcdc),
                selection_bg: h(0x2f5d9e),
                selection_fg: h(0xffffff),
                ansi: AnsiColors {
                    black: h(0x1d1f21),
                    red: h(0xcc6666),
                    green: h(0x8cc06b),
                    yellow: h(0xe6c547),
                    blue: h(0x6c9fe0),
                    magenta: h(0xb294bb),
                    cyan: h(0x5fc0c0),
                    white: h(0xc5c8c6),
                    bright_black: h(0x66696e),
                    bright_red: h(0xff7b7b),
                    bright_green: h(0xa8e07a),
                    bright_yellow: h(0xffdd66),
                    bright_blue: h(0x8ab8ff),
                    bright_magenta: h(0xd6a8e6),
                    bright_cyan: h(0x7de0e0),
                    bright_white: h(0xffffff),
                },
            },
            fonts: FontSizes::default(),
            shape: Shape::default(),
            backdrop: Backdrop::default(),
        }
    }

    /// Tema claro de la casa. Sin blanco puro en las superficies grandes
    /// (deslumbra): paneles en gris azulado muy claro, ventanas, menús y
    /// barras un punto más claros, y blanco solo en los campos. El texto
    /// tiene al menos 4,5:1 de contraste sobre todas ellas (también el
    /// tenue, los enlaces y los colores de estado), los bordes de los
    /// controles 3:1 (véase `apply`) y la selección es azul claro con el
    /// texto en azul oscuro, que también hace de anillo de foco de los
    /// campos. La paleta ANSI está oscurecida para leerse sobre fondo
    /// claro: cada color tiene al menos 4,5:1 sobre el del terminal, y el
    /// negro se lee sobre los normales.
    fn light() -> Self {
        let h = Rgb::hex;
        Theme {
            name: LIGHT_NAME.into(),
            dark: false,
            ui: UiColors {
                background: h(0xeceef2),
                window: h(0xf7f8fa),
                field: h(0xffffff),
                alternate: h(0xe3e6eb),
                text: h(0x1f2328),
                text_weak: h(0x59616b),
                text_strong: h(0x0b0d10),
                accent: h(0xc7dcf6),
                on_accent: h(0x0b3b78),
                button: h(0xe2e6eb),
                button_hover: h(0xd3d9e0),
                button_active: h(0xc2cad3),
                border: h(0xbdc4cd),
                link: h(0x0757b0),
                ok: h(0x1a6e30),
                warn: h(0x8a5300),
                error: h(0xb42318),
            },
            terminal: TerminalColors {
                foreground: h(0x1f2328),
                background: h(0xf9f9f7),
                cursor: h(0x1f2328),
                selection_bg: h(0xb9d5f7),
                selection_fg: h(0x0b0d10),
                ansi: AnsiColors {
                    // Los normales, con la luminosidad justa para que se lean
                    // como texto (4,6:1 sobre el fondo) y el negro se lea
                    // encima de ellos (3,4:1: la barra de htop, por ejemplo).
                    black: h(0x1b1f24),
                    red: h(0xd52f3a),
                    green: h(0x27813a),
                    yellow: h(0x976800),
                    blue: h(0x1a6ed9),
                    magenta: h(0x9d4acd),
                    cyan: h(0x0f7d86),
                    white: h(0x656d78),
                    // Los brillantes, más oscuros: en claro destacan así
                    // (los usan la negrita y las palabras resaltadas).
                    bright_black: h(0x4d5661),
                    bright_red: h(0xa1121e),
                    bright_green: h(0x125c25),
                    bright_yellow: h(0x6b4700),
                    bright_blue: h(0x0849a3),
                    bright_magenta: h(0x6a2a9c),
                    bright_cyan: h(0x095760),
                    bright_white: h(0x6c737e),
                },
            },
            fonts: FontSizes::default(),
            shape: Shape::default(),
            backdrop: Backdrop::default(),
        }
    }

    fn dracula() -> Self {
        let h = Rgb::hex;
        Theme {
            name: "Dracula".into(),
            dark: true,
            ui: UiColors {
                background: h(0x282a36),
                window: h(0x21222c),
                field: h(0x191a21),
                alternate: h(0x343746),
                text: h(0xf8f8f2),
                text_weak: h(0x8f9bc4),
                text_strong: h(0xffffff),
                accent: h(0x6d4fb5),
                on_accent: h(0xffffff),
                button: h(0x44475a),
                button_hover: h(0x565a73),
                button_active: h(0x6272a4),
                border: h(0x44475a),
                link: h(0x8be9fd),
                ok: h(0x50fa7b),
                warn: h(0xf1fa8c),
                error: h(0xff5555),
            },
            terminal: TerminalColors {
                foreground: h(0xf8f8f2),
                background: h(0x282a36),
                cursor: h(0xf8f8f2),
                selection_bg: h(0x44475a),
                selection_fg: h(0xffffff),
                ansi: AnsiColors {
                    black: h(0x21222c),
                    red: h(0xff5555),
                    green: h(0x50fa7b),
                    yellow: h(0xf1fa8c),
                    blue: h(0xbd93f9),
                    magenta: h(0xff79c6),
                    cyan: h(0x8be9fd),
                    white: h(0xf8f8f2),
                    bright_black: h(0x6272a4),
                    bright_red: h(0xff6e6e),
                    bright_green: h(0x69ff94),
                    bright_yellow: h(0xffffa5),
                    bright_blue: h(0xd6acff),
                    bright_magenta: h(0xff92df),
                    bright_cyan: h(0xa4ffff),
                    bright_white: h(0xffffff),
                },
            },
            fonts: FontSizes::default(),
            shape: Shape::default(),
            backdrop: Backdrop::default(),
        }
    }

    fn nord() -> Self {
        let h = Rgb::hex;
        Theme {
            name: "Nord".into(),
            dark: true,
            ui: UiColors {
                background: h(0x2e3440),
                window: h(0x3b4252),
                field: h(0x272c36),
                alternate: h(0x353c4a),
                text: h(0xd8dee9),
                text_weak: h(0x8f9bb3),
                text_strong: h(0xeceff4),
                accent: h(0x5e81ac),
                on_accent: h(0xeceff4),
                button: h(0x434c5e),
                button_hover: h(0x4c566a),
                button_active: h(0x5e6b85),
                border: h(0x4c566a),
                link: h(0x88c0d0),
                ok: h(0xa3be8c),
                warn: h(0xebcb8b),
                error: h(0xbf616a),
            },
            terminal: TerminalColors {
                foreground: h(0xd8dee9),
                background: h(0x2e3440),
                cursor: h(0xd8dee9),
                selection_bg: h(0x4c566a),
                selection_fg: h(0xeceff4),
                ansi: AnsiColors {
                    black: h(0x3b4252),
                    red: h(0xbf616a),
                    green: h(0xa3be8c),
                    yellow: h(0xebcb8b),
                    blue: h(0x81a1c1),
                    magenta: h(0xb48ead),
                    cyan: h(0x88c0d0),
                    white: h(0xe5e9f0),
                    bright_black: h(0x4c566a),
                    bright_red: h(0xbf616a),
                    bright_green: h(0xa3be8c),
                    bright_yellow: h(0xebcb8b),
                    bright_blue: h(0x81a1c1),
                    bright_magenta: h(0xb48ead),
                    bright_cyan: h(0x8fbcbb),
                    bright_white: h(0xeceff4),
                },
            },
            fonts: FontSizes::default(),
            shape: Shape::default(),
            backdrop: Backdrop::default(),
        }
    }

    fn solarized_dark() -> Self {
        let h = Rgb::hex;
        Theme {
            name: "Solarized Oscuro".into(),
            dark: true,
            ui: UiColors {
                background: h(0x002b36),
                window: h(0x073642),
                field: h(0x00222b),
                alternate: h(0x0a3a47),
                text: h(0x93a1a1),
                text_weak: h(0x657b83),
                text_strong: h(0xfdf6e3),
                accent: h(0x268bd2),
                on_accent: h(0xfdf6e3),
                button: h(0x0d4250),
                button_hover: h(0x155566),
                button_active: h(0x1d6a7e),
                border: h(0x174956),
                link: h(0x2aa198),
                ok: h(0x859900),
                warn: h(0xb58900),
                error: h(0xdc322f),
            },
            terminal: TerminalColors {
                foreground: h(0x839496),
                background: h(0x002b36),
                cursor: h(0x93a1a1),
                selection_bg: h(0x174956),
                selection_fg: h(0xfdf6e3),
                ansi: AnsiColors {
                    black: h(0x073642),
                    red: h(0xdc322f),
                    green: h(0x859900),
                    yellow: h(0xb58900),
                    blue: h(0x268bd2),
                    magenta: h(0xd33682),
                    cyan: h(0x2aa198),
                    white: h(0xeee8d5),
                    bright_black: h(0x586e75),
                    bright_red: h(0xcb4b16),
                    bright_green: h(0x93a1a1),
                    bright_yellow: h(0x657b83),
                    bright_blue: h(0x839496),
                    bright_magenta: h(0x6c71c4),
                    bright_cyan: h(0x93a1a1),
                    bright_white: h(0xfdf6e3),
                },
            },
            fonts: FontSizes::default(),
            shape: Shape::default(),
            backdrop: Backdrop::default(),
        }
    }

    /// Temas que vienen con la aplicación (no se pueden modificar).
    pub fn builtins() -> Vec<Theme> {
        vec![
            Theme::base(),
            Theme::light(),
            Theme::dracula(),
            Theme::nord(),
            Theme::solarized_dark(),
        ]
    }

    /// Ajusta los valores numéricos a rangos razonables.
    pub fn sanitize(&mut self) {
        let fix = |v: f32, min: f32, max: f32, default: f32| {
            if v.is_finite() {
                v.clamp(min, max)
            } else {
                default
            }
        };
        // Una medida «automática» (negativa) se deriva de la que depende.
        let derived = |v: f32, from: f32| if v.is_finite() && v >= 0.0 { v } else { from };
        let f = &mut self.fonts;
        f.ui = fix(f.ui, 8.0, 32.0, 14.0);
        f.terminal = fix(f.terminal, 6.0, 48.0, 14.0);
        f.heading = fix(derived(f.heading, (f.ui * 1.45).round()), 8.0, 48.0, 20.0);
        f.small = fix(derived(f.small, f.ui * 0.75), 6.0, 32.0, 10.5);
        f.button = fix(derived(f.button, f.ui), 8.0, 32.0, 14.0);
        f.server_bar = fix(
            derived(f.server_bar, (f.ui * 0.86).round()),
            7.0,
            28.0,
            12.0,
        );
        f.terminal_line_height = fix(f.terminal_line_height, 0.8, 2.5, 1.0);
        f.terminal_letter_spacing = fix(f.terminal_letter_spacing, -1.0, 8.0, 0.0);
        f.ui_line_spacing = fix(f.ui_line_spacing, 0.0, 12.0, 0.0);
        f.ui_family = f.ui_family.trim().chars().take(400).collect();
        f.terminal_family = f.terminal_family.trim().chars().take(400).collect();
        let s = &mut self.shape;
        s.rounding = fix(s.rounding, 0.0, 16.0, 4.0);
        s.spacing = fix(s.spacing, 0.0, 30.0, 8.0);
        s.spacing_y = fix(derived(s.spacing_y, s.spacing * 0.5), 0.0, 30.0, 4.0);
        s.button_padding_x = fix(derived(s.button_padding_x, s.spacing), 0.0, 40.0, 8.0);
        s.button_padding_y = fix(
            derived(s.button_padding_y, (s.spacing * 0.25).max(1.0)),
            0.0,
            24.0,
            2.0,
        );
        s.row_height = fix(s.row_height, 10.0, 48.0, 18.0);
        s.window_margin = fix(s.window_margin, 0.0, 32.0, 6.0);
        s.menu_margin = fix(s.menu_margin, 0.0, 32.0, 6.0);
        s.indent = fix(s.indent, 4.0, 48.0, 18.0);
        s.scroll_bar = fix(s.scroll_bar, 2.0, 24.0, 6.0);
        s.border = fix(s.border, 0.0, 4.0, 1.0);
        s.terminal_padding = fix(s.terminal_padding, 0.0, 48.0, 4.0);
        self.backdrop.sanitize();
        self.name = self.name.trim().chars().take(60).collect();
    }

    /// Lee un tema de un texto JSON, con errores comprensibles.
    pub fn from_json(text: &str) -> Result<Theme> {
        let mut theme: Theme = serde_json::from_str(text).map_err(|e| {
            anyhow!(
                "{}",
                trf!(
                    "El tema no es válido (línea {line}, columna {column}): {e}",
                    line = e.line(),
                    column = e.column(),
                    e
                )
            )
        })?;
        theme.sanitize();
        if theme.name.is_empty() {
            bail!("{}", tr("El tema no tiene nombre (campo «nombre»)"));
        }
        Ok(theme)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Aplica el tema a toda la interfaz y al terminal.
    pub fn apply(&self, ctx: &egui::Context) {
        // Tipos de letra (solo se recargan si han cambiado).
        let warnings = crate::fonts::apply(ctx, &self.fonts.ui_family, &self.fonts.terminal_family);
        *FONT_WARNINGS.write().unwrap() = warnings;
        use egui::{CornerRadius, FontFamily, FontId, Stroke, TextStyle};
        ctx.set_theme(if self.dark {
            egui::ThemePreference::Dark
        } else {
            egui::ThemePreference::Light
        });
        let theme = self.clone();
        ctx.all_styles_mut(move |style| {
            let c = &theme.ui;
            let radius = CornerRadius::same(theme.shape.rounding.round() as u8);
            let mut v = if theme.dark {
                egui::Visuals::dark()
            } else {
                egui::Visuals::light()
            };
            v.dark_mode = theme.dark;
            v.panel_fill = c.background.color32();
            v.window_fill = c.window.color32();
            v.extreme_bg_color = c.field.color32();
            v.text_edit_bg_color = Some(c.field.color32());
            v.faint_bg_color = c.alternate.color32();
            v.code_bg_color = c.alternate.color32();
            v.weak_text_color = Some(c.text_weak.color32());
            v.hyperlink_color = c.link.color32();
            v.warn_fg_color = c.warn.color32();
            v.error_fg_color = c.error.color32();
            let border = theme.shape.border;
            v.window_stroke = Stroke::new(border, c.border.color32());
            v.window_corner_radius = radius;
            v.menu_corner_radius = radius;
            v.selection.bg_fill = c.accent.color32();
            v.selection.stroke = Stroke::new(1.0, c.on_accent.color32());

            let w = &mut v.widgets;
            w.noninteractive.bg_fill = c.background.color32();
            w.noninteractive.weak_bg_fill = c.background.color32();
            w.noninteractive.bg_stroke = Stroke::new(border, c.border.color32());
            w.noninteractive.fg_stroke = Stroke::new(1.0, c.text.color32());
            w.inactive.bg_fill = c.button.color32();
            w.inactive.weak_bg_fill = c.button.color32();
            w.inactive.bg_stroke = Stroke::NONE;
            if !theme.dark {
                // En claro, los controles (botones, campos, casillas) llevan
                // un borde: sin él, un campo blanco no se distingue de una
                // ventana clara. Entre el de los separadores y el texto
                // tenue: con los temas claros de la casa, 3:1 sobre el
                // fondo.
                let outline = c
                    .border
                    .color32()
                    .lerp_to_gamma(c.text_weak.color32(), 0.65);
                w.inactive.bg_stroke = Stroke::new(border, outline);
            }
            w.inactive.fg_stroke = Stroke::new(1.0, c.text.color32());
            w.hovered.bg_fill = c.button_hover.color32();
            w.hovered.weak_bg_fill = c.button_hover.color32();
            w.hovered.bg_stroke = Stroke::new(border, c.text_weak.color32());
            w.hovered.fg_stroke = Stroke::new(1.5, c.text_strong.color32());
            w.active.bg_fill = c.button_active.color32();
            w.active.weak_bg_fill = c.button_active.color32();
            w.active.bg_stroke = Stroke::new(border, c.text_strong.color32());
            w.active.fg_stroke = Stroke::new(2.0, c.text_strong.color32());
            w.open.bg_fill = c.button_active.color32();
            w.open.weak_bg_fill = c.button_active.color32();
            w.open.bg_stroke = Stroke::new(border, c.border.color32());
            w.open.fg_stroke = Stroke::new(1.0, c.text_strong.color32());
            for state in [
                &mut w.noninteractive,
                &mut w.inactive,
                &mut w.hovered,
                &mut w.active,
                &mut w.open,
            ] {
                state.corner_radius = radius;
            }
            style.visuals = v;

            let f = &theme.fonts;
            style.text_styles = [
                (
                    TextStyle::Small,
                    FontId::new(f.small, FontFamily::Proportional),
                ),
                (TextStyle::Body, FontId::new(f.ui, FontFamily::Proportional)),
                (
                    TextStyle::Button,
                    FontId::new(f.button, FontFamily::Proportional),
                ),
                (
                    TextStyle::Heading,
                    FontId::new(f.heading, FontFamily::Proportional),
                ),
                (
                    TextStyle::Monospace,
                    FontId::new(f.ui, FontFamily::Monospace),
                ),
            ]
            .into();
            let shape = &theme.shape;
            let sp = &mut style.spacing;
            sp.item_spacing = egui::vec2(shape.spacing, shape.spacing_y);
            sp.button_padding = egui::vec2(shape.button_padding_x, shape.button_padding_y);
            sp.interact_size.y = shape.row_height;
            sp.window_margin = egui::Margin::same(shape.window_margin.round() as i8);
            sp.menu_margin = egui::Margin::same(shape.menu_margin.round() as i8);
            sp.indent = shape.indent;
            sp.scroll.bar_width = shape.scroll_bar;
            sp.scroll.floating_width = (shape.scroll_bar * 0.5).max(2.0);
            sp.extra_text_line_spacing = f.ui_line_spacing;
        });

        *CURRENT.write().unwrap() = Some(Applied::from_theme(self));
        ctx.request_repaint();
    }
}

/// Colores y medidas del terminal ya resueltos, listos para dibujar.
#[derive(Debug, Clone, PartialEq)]
pub struct TermPalette {
    pub foreground: Color32,
    pub background: Color32,
    pub cursor: Color32,
    pub selection_bg: Color32,
    pub selection_fg: Color32,
    pub ansi: [Color32; 16],
    pub font_size: f32,
    /// Alto de línea respecto al de la letra.
    pub line_height: f32,
    /// Píxeles añadidos entre letras.
    pub letter_spacing: f32,
    /// Margen entre el borde y el texto.
    pub padding: f32,
    /// Fondo decorativo y el identificador de su imagen.
    pub backdrop: Arc<Backdrop>,
    pub backdrop_key: u64,
}

struct Applied {
    ok: Color32,
    warn: Color32,
    error: Color32,
    server_bar_font: f32,
    terminal: TermPalette,
}

impl Applied {
    fn from_theme(theme: &Theme) -> Self {
        let t = &theme.terminal;
        Applied {
            ok: theme.ui.ok.color32(),
            warn: theme.ui.warn.color32(),
            error: theme.ui.error.color32(),
            server_bar_font: theme.fonts.server_bar,
            terminal: TermPalette {
                foreground: t.foreground.color32(),
                background: t.background.color32(),
                cursor: t.cursor.color32(),
                selection_bg: t.selection_bg.color32(),
                selection_fg: t.selection_fg.color32(),
                ansi: t.ansi.to_array().map(Rgb::color32),
                font_size: theme.fonts.terminal,
                line_height: theme.fonts.terminal_line_height,
                letter_spacing: theme.fonts.terminal_letter_spacing,
                padding: theme.shape.terminal_padding,
                backdrop_key: theme.backdrop.image_key(),
                backdrop: Arc::new(theme.backdrop.clone()),
            },
        }
    }
}

#[cfg(test)]
impl Theme {
    /// La paleta del terminal de este tema, sin aplicarlo.
    pub(crate) fn terminal_palette(&self) -> TermPalette {
        Applied::from_theme(self).terminal
    }
}

static CURRENT: RwLock<Option<Applied>> = RwLock::new(None);

/// Tipos de letra del tema activo que no se pudieron cargar.
static FONT_WARNINGS: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// Avisos sobre los tipos de letra del tema activo (p. ej. uno que no está
/// instalado en este equipo).
pub fn font_warnings() -> Vec<String> {
    FONT_WARNINGS.read().unwrap().clone()
}

fn with_applied<T>(read: impl FnOnce(&Applied) -> T) -> T {
    let guard = CURRENT.read().unwrap();
    match guard.as_ref() {
        Some(applied) => read(applied),
        // Aún no se ha aplicado ningún tema (pruebas, arranque).
        None => read(&Applied::from_theme(&Theme::base())),
    }
}

/// Color de «todo bien» del tema activo.
pub fn ok_color() -> Color32 {
    with_applied(|a| a.ok)
}

/// Color de aviso del tema activo.
pub fn warn_color() -> Color32 {
    with_applied(|a| a.warn)
}

/// Color de error del tema activo.
pub fn error_color() -> Color32 {
    with_applied(|a| a.error)
}

/// Tamaño de letra de la barra de información del servidor.
pub fn server_bar_font() -> f32 {
    with_applied(|a| a.server_bar_font)
}

/// Paleta del terminal del tema activo.
pub fn terminal_palette() -> TermPalette {
    with_applied(|a| a.terminal.clone())
}

/// Nombre de fichero seguro para un tema.
fn file_stem(name: &str) -> String {
    let stem: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if stem.is_empty() { "tema".into() } else { stem }
}

/// `true` si dos temas van al mismo fichero: sus nombres solo se distinguen en
/// signos o espacios y, en Windows y macOS, tampoco cuentan las mayúsculas.
fn same_file(one: &str, other: &str) -> bool {
    let (one, other) = (file_stem(one), file_stem(other));
    one == other
        || cfg!(any(windows, target_os = "macos")) && one.to_lowercase() == other.to_lowercase()
}

/// Temas disponibles: los integrados más los del usuario (en disco).
pub struct ThemeStore {
    dir: PathBuf,
    builtin: Vec<Theme>,
    user: Vec<Theme>,
    /// Ficheros de la carpeta de temas que no se pudieron leer.
    pub load_errors: Vec<String>,
}

/// Tamaño máximo de un fichero de tema (puede llevar dentro una imagen).
const MAX_THEME_FILE: u64 = 16 * 1024 * 1024;

fn could_not_read(path: &Path) -> String {
    trf!("No se pudo leer {path}", path = path.display())
}

fn read_theme_file(path: &Path) -> Result<Theme> {
    let meta = std::fs::metadata(path).with_context(|| could_not_read(path))?;
    if !meta.is_file() {
        bail!("{}", trf!("{path} no es un fichero", path = path.display()));
    }
    if meta.len() > MAX_THEME_FILE {
        bail!(
            "{}",
            trf!(
                "{path} es demasiado grande para ser un tema",
                path = path.display()
            )
        );
    }
    let text = std::fs::read_to_string(path).with_context(|| could_not_read(path))?;
    Theme::from_json(&text)
}

impl ThemeStore {
    pub fn load(dir: &Path) -> Self {
        let mut store = Self {
            dir: dir.to_path_buf(),
            builtin: Theme::builtins(),
            user: vec![],
            load_errors: vec![],
        };
        let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|rd| rd.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        paths.sort();
        for path in paths {
            // (Los que se apartaron por no entenderse ya no son temas.)
            if path.extension().is_none_or(|e| e != "json") || crate::damaged::is_copy(&path) {
                continue;
            }
            match read_theme_file(&path) {
                Ok(theme) if !store.exists(&theme.name) => store.user.push(theme),
                Ok(theme) => store.load_errors.push(trf!(
                    "{path}: nombre repetido «{name}»",
                    path = path.display(),
                    name = theme.name
                )),
                Err(e) => store.load_errors.push(format!("{e:#}")),
            }
        }
        store
    }

    pub fn names(&self) -> Vec<(String, bool)> {
        self.builtin
            .iter()
            .map(|t| (t.name.clone(), true))
            .chain(self.user.iter().map(|t| (t.name.clone(), false)))
            .collect()
    }

    pub fn get(&self, name: &str) -> Option<&Theme> {
        self.builtin
            .iter()
            .chain(&self.user)
            .find(|t| t.name == name)
    }

    pub fn exists(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    pub fn is_builtin(&self, name: &str) -> bool {
        self.builtin.iter().any(|t| t.name == name)
    }

    /// Nombre libre a partir de uno deseado («X», «X 2», «X 3»…).
    pub fn free_name(&self, wanted: &str) -> String {
        let wanted = wanted.trim();
        if !self.exists(wanted) {
            return wanted.to_string();
        }
        (2..)
            .map(|n| format!("{wanted} {n}"))
            .find(|n| !self.exists(n))
            .unwrap_or_else(|| wanted.to_string())
    }

    fn path_for(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{}.json", file_stem(name)))
    }

    /// Guarda (o actualiza) un tema del usuario. `previous_name` permite
    /// renombrarlo.
    pub fn save_user(&mut self, mut theme: Theme, previous_name: Option<&str>) -> Result<()> {
        theme.sanitize();
        if theme.name.is_empty() {
            bail!("{}", tr("El tema necesita un nombre"));
        }
        if self.is_builtin(&theme.name) {
            bail!(
                "{}",
                trf!(
                    "«{name}» es un tema integrado; elige otro nombre",
                    name = theme.name
                )
            );
        }
        let renaming = previous_name.is_some_and(|p| p != theme.name);
        if (renaming || previous_name.is_none()) && self.exists(&theme.name) {
            bail!(
                "{}",
                trf!("Ya existe un tema llamado «{name}»", name = theme.name)
            );
        }
        let path = self.path_for(&theme.name);
        let mut written = Ok(());
        if path.exists() && !self.user.iter().any(|t| same_file(&t.name, &theme.name)) {
            // Hay un fichero que no se pudo cargar: no se pisa.
            written = crate::damaged::set_aside(&path);
        }
        written
            .and_then(|()| crate::paths::write_private(&path, theme.to_json().as_bytes()))
            .with_context(|| {
                trf!(
                    "No se pudo guardar el tema en {path}",
                    path = self.dir.display()
                )
            })?;
        if let Some(previous) = previous_name {
            self.user.retain(|t| t.name != previous);
        }
        self.user.retain(|t| t.name != theme.name);
        self.user.push(theme);
        self.user.sort_by_key(|t| t.name.to_lowercase());
        if let Some(previous) = previous_name.filter(|_| renaming) {
            self.discard_file(previous);
        }
        Ok(())
    }

    /// Borra el fichero de un tema que ya no está en la lista, salvo que ahora
    /// sea el de otro que sí está (véase [`same_file`]).
    fn discard_file(&self, name: &str) {
        if !self.user.iter().any(|t| same_file(&t.name, name)) {
            let _ = std::fs::remove_file(self.path_for(name));
        }
    }

    pub fn delete_user(&mut self, name: &str) -> Result<()> {
        if self.is_builtin(name) {
            bail!("{}", tr("Los temas integrados no se pueden eliminar"));
        }
        self.user.retain(|t| t.name != name);
        self.discard_file(name);
        Ok(())
    }

    /// Importa un tema desde un fichero. Si el nombre ya existe se le añade
    /// un número. Devuelve el nombre con el que queda guardado.
    pub fn import(&mut self, path: &Path) -> Result<String> {
        let mut theme = read_theme_file(path)?;
        theme.name = self.free_name(&theme.name);
        let name = theme.name.clone();
        self.save_user(theme, None)?;
        Ok(name)
    }
}

/// Escribe un tema en la ruta indicada (para compartirlo o editarlo fuera).
pub fn export(theme: &Theme, path: &Path) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, theme.to_json())
        .with_context(|| trf!("No se pudo escribir {path}", path = path.display()))
}

/// Carpeta sugerida para exportar: Descargas, o la carpeta personal.
pub fn default_export_dir() -> PathBuf {
    dirs::download_dir().unwrap_or_else(crate::paths::home_dir)
}

/// Preferencias de la aplicación.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Tema elegido a mano. Es el que vale sin el modo automático, o cuando
    /// no se puede saber cómo está el sistema.
    #[serde(rename = "tema")]
    pub theme: String,
    /// Elegir el tema solo, según el sistema esté en modo claro u oscuro.
    #[serde(rename = "tema_automatico")]
    pub theme_auto: bool,
    /// Tema del modo automático con el sistema en claro.
    #[serde(rename = "tema_claro")]
    pub theme_light: String,
    /// Tema del modo automático con el sistema en oscuro.
    #[serde(rename = "tema_oscuro")]
    pub theme_dark: String,
    /// Servidor X para las aplicaciones gráficas reenviadas.
    #[serde(rename = "servidor_x")]
    pub x_server: XServerSettings,
    /// Barra de información del servidor bajo los terminales SSH.
    #[serde(rename = "barra_servidor")]
    pub server_bar: ServerBar,
    /// Abrir RDP con el cliente integrado (si la edición lo incluye y la
    /// sesión lo pide) o siempre con el cliente externo del sistema.
    #[serde(rename = "rdp_integrado")]
    pub rdp_embedded: bool,
    /// Distribución de teclado que anuncia el cliente RDP integrado (véase
    /// `rdp::keyboard`). Vacía: la de este equipo.
    #[serde(rename = "teclado_rdp")]
    pub rdp_keyboard: String,
    /// Registro de las sesiones de terminal en ficheros.
    #[serde(rename = "registro")]
    pub log: crate::session_log::LogSettings,
    /// Volver a conectar solo cuando un terminal o un explorador de ficheros
    /// pierde la conexión.
    #[serde(rename = "reconectar")]
    pub reconnect: bool,
    /// Intentos de reconexión antes de desistir.
    #[serde(rename = "reintentos")]
    pub reconnect_attempts: u32,
    /// Reabrir al arrancar las pestañas que había al cerrar.
    #[serde(rename = "restaurar_pestanas")]
    pub restore_tabs: bool,
    /// Espacio de trabajo que se abre al arrancar, en lugar de las pestañas
    /// de la última vez ([`crate::workspaces`]).
    #[serde(rename = "espacio_al_arrancar")]
    pub startup_workspace: Option<uuid::Uuid>,
    /// Orden del editor para los ficheros remotos (vacía = el del sistema).
    #[serde(rename = "editor")]
    pub editor: String,
    /// Marcar las pestañas de terminal con salida nueva sin ver.
    #[serde(rename = "avisar_actividad")]
    pub activity_notice: bool,
    /// Avisos del sistema operativo (fuera de la ventana): qué avisa y
    /// cuándo (véase [`crate::system_notice`]).
    #[serde(rename = "avisos_sistema")]
    pub system_notices: crate::system_notice::SystemNotices,
    /// Palabras resaltadas y enlaces en los terminales.
    #[serde(rename = "resaltado")]
    pub highlight: crate::highlight::Highlight,
    /// Abrir los enlaces de los terminales con un clic; si no, con
    /// Ctrl+clic. Va suelto y no con los demás del resaltado: una versión
    /// que no lo conozca lo conserva al sincronizar, y ahí lo perdería.
    #[serde(rename = "enlaces_con_un_clic")]
    pub link_click: bool,
    /// Proxy por el que salen las conexiones (su contraseña va al baúl).
    /// Con un perfil de red activo manda el suyo (véase
    /// [`crate::net_profile`]).
    #[serde(rename = "proxy")]
    pub proxy: crate::proxy::ProxySettings,
    /// Perfiles de red (la oficina, casa, una VPN…): cambian en bloque el
    /// proxy de salida, los saltos por defecto y el agente SSH.
    #[serde(rename = "perfiles_red")]
    pub net_profiles: Vec<crate::net_profile::NetProfile>,
    /// Perfil de red activo; sin él, los ajustes generales. Es de cada
    /// máquina (depende de dónde esté): no se sincroniza.
    #[serde(rename = "perfil_red")]
    pub net_profile: Option<uuid::Uuid>,
    /// Elegir solo el perfil de red según lo que se vea de esta máquina
    /// (véase [`crate::net_profile`]). Es de cada máquina: no se sincroniza.
    #[serde(rename = "detectar_red")]
    pub net_detect: bool,
    /// Shell de los terminales locales (programa y argumentos); vacía, la
    /// habitual del sistema.
    #[serde(rename = "shell_local")]
    pub local_shell: String,
    /// Minutos sin usar la aplicación tras los que el baúl se bloquea solo
    /// (0 = nunca).
    #[serde(rename = "bloqueo_baul")]
    pub vault_autolock: u32,
    /// Desbloquear el baúl con el sistema (llavero, Windows Hello, Touch
    /// ID): su contraseña maestra está guardada en el almacén seguro de este
    /// equipo. Es de cada máquina: no se sincroniza.
    #[serde(rename = "desbloqueo_con_sistema")]
    pub vault_os_unlock: bool,
    /// Atajos de teclado de la aplicación (paleta, cambiar de pestaña…).
    #[serde(rename = "atajos")]
    pub app_shortcuts: bool,
    /// Atajos de teclado cambiados, y el botón derecho y la selección en el
    /// terminal ([`crate::keymap`]).
    #[serde(rename = "teclado")]
    pub keyboard: crate::keymap::KeyboardSettings,
    /// Qué hace la tecla Opción en macOS: escribir los caracteres de la
    /// distribución (de fábrica) o funcionar como Meta (véase
    /// [`crate::keymap::OptionKey`]). Es de cada máquina: no se sincroniza.
    #[serde(rename = "tecla_opcion")]
    pub option_key: crate::keymap::OptionKey,
    /// Preguntar antes de pegar varias líneas en un terminal.
    #[serde(rename = "confirmar_pegado")]
    pub confirm_paste: bool,
    /// Preguntar antes de cerrar pestañas (o la aplicación) con sesiones
    /// conectadas.
    #[serde(rename = "confirmar_cierre")]
    pub confirm_close: bool,
    /// Avisar cuando haya una versión nueva publicada (una consulta a
    /// github.com al arrancar, como mucho una al día).
    #[serde(rename = "avisar_versiones")]
    pub check_updates: bool,
    /// Descargar la versión nueva en cuanto se sepa de ella e instalarla al
    /// cerrar GodRemote (véase [`crate::updater`]). Es de cada máquina: no se
    /// sincroniza.
    #[serde(rename = "instalar_versiones")]
    pub install_updates: bool,
    /// Idioma de la interfaz (de fábrica, el del sistema).
    #[serde(rename = "idioma")]
    pub language: crate::i18n::Language,
    /// Panel de estado: refresco, tope de conexiones y umbrales de alerta.
    #[serde(rename = "panel_estado")]
    pub dashboard: crate::dashboard::DashboardSettings,
    /// Agente SSH que se usa en Windows: el de OpenSSH, Pageant o el
    /// primero de los dos que tenga claves.
    #[serde(rename = "agente")]
    pub agent: crate::agent::AgentChoice,
    /// Disparadores: reglas que reaccionan a lo que aparece en los
    /// terminales, y el aviso de fin de orden larga.
    #[serde(rename = "disparadores")]
    pub triggers: crate::triggers::TriggerSettings,
    /// Historial de las órdenes que se ejecutan en cada equipo.
    #[serde(rename = "historial")]
    pub history: crate::cmd_history::HistorySettings,
    /// Abrir los enlaces y los destinos de la línea de órdenes en la ventana
    /// que ya esté abierta, en lugar de en una nueva.
    #[serde(rename = "una_sola_ventana")]
    pub single_window: bool,
    /// Carpetas marcadas del panel local del explorador SFTP. Son rutas de
    /// esta máquina: no se sincronizan.
    #[serde(rename = "marcadores_locales")]
    pub local_bookmarks: Vec<crate::sftp::bookmarks::Bookmark>,
    /// Herramienta de Bitwarden (`bw`): una ruta o un nombre que se busca en
    /// el PATH; vacía, `bw`. Es de cada máquina: no se sincroniza.
    #[serde(rename = "programa_bitwarden")]
    pub bitwarden_cli: String,
    /// Agente SSH en otra ruta (el socket o la tubería del de un gestor de
    /// contraseñas); vacía, `SSH_AUTH_SOCK` o la tubería de OpenSSH. Es de
    /// cada máquina: no se sincroniza.
    #[serde(rename = "ruta_agente_ssh")]
    pub ssh_agent_path: String,
    /// Portapapeles desde el servidor (OSC 52) y marcas del resultado de
    /// cada orden en el terminal.
    #[serde(rename = "integracion_terminal")]
    pub term_integration: crate::terminal::Integration,
    /// Mostrar imágenes en el terminal (sixel, kitty, iTerm2).
    #[serde(rename = "imagenes_terminal")]
    pub term_images: bool,
    /// Marcar en el árbol de equipos el protocolo (RDP, VNC…) y los que
    /// conectan a través de saltos.
    #[serde(rename = "marcas_arbol")]
    pub tree_marks: bool,
    /// Ventana sin la barra de título del sistema: la barra de arriba de
    /// GodRemote lleva minimizar, maximizar y cerrar (véase
    /// `ui::titlebar`). De fábrica, solo en Windows; en macOS no se usa. Es
    /// de cada máquina: no se sincroniza.
    #[serde(rename = "barra_titulo_integrada")]
    pub integrated_titlebar: bool,
    /// Keepalive de las conexiones (cada equipo o carpeta puede tener el
    /// suyo): véase [`crate::keepalive`].
    #[serde(rename = "keepalive")]
    pub keepalive: crate::keepalive::Keepalive,
    /// Disposición de la barra superior: orden, grupos y botones ocultos
    /// (véase [`crate::menu_layout`]). Sin elementos, la de fábrica.
    #[serde(rename = "barra_superior")]
    pub top_bar: crate::menu_layout::MenuLayout,
    /// Categoría de la ventana de ajustes que se vio la última vez (véase
    /// `ui::settings_view`); vacía, la primera. Es de cada máquina: no se
    /// sincroniza.
    #[serde(rename = "categoria_ajustes")]
    pub settings_category: String,
    /// Navegador tunelizado: qué navegador de esta máquina se usa y cómo se
    /// abre su ventana (véase [`crate::browser`]). Es de cada máquina: no se
    /// sincroniza.
    #[serde(rename = "navegador")]
    pub browser: crate::browser::BrowserSettings,
    /// Líneas que se guardan de cada fichero que se está siguiendo en la
    /// ventana de «📜 Seguir» (véase [`crate::sftp::follow`]).
    #[serde(rename = "lineas_seguidas")]
    pub follow_lines: u32,
    /// Modo presentación: tapa en toda la interfaz los nombres de los
    /// equipos, los usuarios y las direcciones IP (véase [`crate::mask`]).
    /// Se guarda, para que una grabación no se quede al descubierto si hay
    /// que reiniciar a media reunión. Es de cada máquina (depende de qué
    /// pantalla se esté compartiendo): no se sincroniza.
    #[serde(rename = "modo_presentacion")]
    pub presentation: bool,
    /// Copias programadas de carpetas (véase [`crate::sftp::schedule`]).
    /// La mitad de cada tarea es una ruta de esta máquina: no se
    /// sincronizan.
    #[serde(
        rename = "copias_programadas",
        deserialize_with = "crate::sftp::schedule::lenient"
    )]
    pub copy_tasks: Vec<crate::sftp::schedule::CopyTask>,
}

/// Dónde se muestran las aplicaciones gráficas que llegan por X11.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct XServerSettings {
    /// Usar el servidor X integrado (en una pestaña) y no el del sistema.
    #[serde(rename = "integrado")]
    pub embedded: bool,
    /// Aceptar también programas de este equipo (`DISPLAY=127.0.0.1:N`).
    #[serde(rename = "local")]
    pub listen_local: bool,
    /// Mostrar cada aplicación en su propia ventana del sistema, y no todas
    /// dentro de la pestaña «Servidor X».
    #[serde(rename = "ventanas")]
    pub windows: bool,
}

// (Fuera de Windows todo queda en `false`, pero no es derivable.)
#[allow(clippy::derivable_impls)]
impl Default for XServerSettings {
    fn default() -> Self {
        Self {
            // En Windows no suele haber un servidor X; en Linux y macOS el
            // del sistema entiende más extensiones.
            embedded: cfg!(windows),
            listen_local: false,
            windows: false,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: BASE_NAME.into(),
            theme_auto: true,
            theme_light: LIGHT_NAME.into(),
            theme_dark: BASE_NAME.into(),
            server_bar: ServerBar::default(),
            rdp_embedded: true,
            rdp_keyboard: String::new(),
            log: Default::default(),
            reconnect: true,
            reconnect_attempts: 6,
            restore_tabs: false,
            startup_workspace: None,
            editor: String::new(),
            activity_notice: true,
            system_notices: Default::default(),
            highlight: Default::default(),
            link_click: true,
            x_server: Default::default(),
            proxy: Default::default(),
            net_profiles: vec![],
            net_profile: None,
            net_detect: false,
            local_shell: String::new(),
            vault_autolock: 15,
            vault_os_unlock: false,
            app_shortcuts: true,
            keyboard: Default::default(),
            option_key: Default::default(),
            confirm_paste: true,
            confirm_close: true,
            check_updates: true,
            install_updates: true,
            language: Default::default(),
            dashboard: Default::default(),
            agent: Default::default(),
            triggers: Default::default(),
            history: Default::default(),
            single_window: true,
            local_bookmarks: vec![],
            bitwarden_cli: String::new(),
            ssh_agent_path: String::new(),
            term_integration: Default::default(),
            term_images: true,
            tree_marks: true,
            integrated_titlebar: cfg!(windows),
            keepalive: Default::default(),
            top_bar: Default::default(),
            settings_category: String::new(),
            browser: Default::default(),
            follow_lines: crate::sftp::follow::DEFAULT_LINES,
            presentation: false,
            copy_tasks: vec![],
        }
    }
}

impl Settings {
    /// Los ajustes guardados, o los de fábrica si no los hay o no se entienden.
    pub fn load(path: &Path) -> Self {
        Self::read(path)
            .map(|(settings, _)| settings)
            .unwrap_or_default()
    }

    /// Lee los ajustes y dice cuántas de sus tareas y comprobaciones no se
    /// entienden (se dejan fuera). Sin fichero son los de fábrica; si no se
    /// entiende entero, es un error.
    pub fn read(path: &Path) -> Result<(Self, usize)> {
        let (mut settings, left) = match std::fs::read(path) {
            Ok(data) => Self::from_json(&data)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Self::default(), 0),
            Err(e) => return Err(e.into()),
        };
        settings.server_bar.sanitize();
        settings.dashboard.sanitize();
        settings.highlight.sanitize();
        settings.triggers.sanitize();
        settings.history.sanitize();
        crate::sftp::bookmarks::sanitize(&mut settings.local_bookmarks);
        settings.reconnect_attempts = settings.reconnect_attempts.clamp(1, 50);
        settings.vault_autolock = settings.vault_autolock.min(24 * 60);
        settings.keepalive = settings.keepalive.sanitized();
        settings.follow_lines = settings.follow_lines.clamp(
            crate::sftp::follow::MIN_LINES,
            crate::sftp::follow::MAX_LINES,
        );
        crate::sftp::schedule::sanitize(&mut settings.copy_tasks);
        crate::net_profile::sanitize(&mut settings.net_profiles);
        Ok((settings, left))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        crate::paths::write_private(path, &serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }

    fn from_json(data: &[u8]) -> Result<(Self, usize)> {
        let fields: serde_json::Map<_, _> = serde_json::from_slice(data)?;
        let asked_before = fields.contains_key("tema_automatico");
        // Dos listas se leen aunque algún elemento no se entienda.
        let tasks = crate::damaged::written(fields.get("copias_programadas"));
        let panel = fields.get("panel_estado");
        let checks = panel.and_then(|panel| panel.get("comprobaciones"));
        let checks = crate::damaged::written(checks);
        let mut settings: Settings = serde_json::from_value(fields.into())?;
        let left = tasks.saturating_sub(settings.copy_tasks.len())
            + checks.saturating_sub(settings.dashboard.checks.len());
        // Preferencias de antes de que existiera el modo automático: quien
        // había elegido un tema lo conserva; quien seguía con el de fábrica
        // pasa a seguir al sistema, que es el comportamiento de fábrica ahora.
        if !asked_before {
            settings.theme_auto = settings.theme == BASE_NAME;
        }
        Ok((settings, left))
    }

    /// Nombre del tema que toca ahora. `system_dark` es el modo del sistema
    /// (`Some(true)` oscuro, `Some(false)` claro), si se ha podido saber.
    pub fn active_theme(&self, system_dark: Option<bool>) -> &str {
        match system_dark {
            Some(true) if self.theme_auto => &self.theme_dark,
            Some(false) if self.theme_auto => &self.theme_light,
            _ => &self.theme,
        }
    }

    /// Recuerda `name` como el tema elegido: en automático, para el modo en
    /// que está ahora el sistema; si no, como tema fijo.
    pub fn choose_theme(&mut self, name: &str, system_dark: Option<bool>) {
        let slot = match system_dark {
            Some(true) if self.theme_auto => &mut self.theme_dark,
            Some(false) if self.theme_auto => &mut self.theme_light,
            _ => &mut self.theme,
        };
        *slot = name.to_string();
    }

    /// Un tema ha cambiado de nombre: se le sigue la pista.
    pub fn rename_theme(&mut self, old: &str, new: &str) {
        for slot in [&mut self.theme, &mut self.theme_light, &mut self.theme_dark] {
            if slot == old {
                *slot = new.to_string();
            }
        }
    }

    /// Donde se nombre un tema que ya no existe vuelve el de fábrica.
    pub fn fix_themes(&mut self, exists: impl Fn(&str) -> bool) {
        let defaults = [
            (&mut self.theme, BASE_NAME),
            (&mut self.theme_light, LIGHT_NAME),
            (&mut self.theme_dark, BASE_NAME),
        ];
        for (slot, default) in defaults {
            if !exists(slot) {
                *slot = default.to_string();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_parse_and_print() {
        assert_eq!(Rgb::parse("#1e90ff"), Some(Rgb([0x1e, 0x90, 0xff])));
        assert_eq!(Rgb::parse("1E90FF"), Some(Rgb([0x1e, 0x90, 0xff])));
        assert_eq!(Rgb::parse(" #abc "), Some(Rgb([0xaa, 0xbb, 0xcc])));
        assert_eq!(Rgb::parse("#12345"), None);
        assert_eq!(Rgb::parse("rojo"), None);
        assert_eq!(Rgb::parse("#ññññññ"), None);
        assert_eq!(Rgb::hex(0x0a0b0c).to_hex(), "#0a0b0c");
    }

    #[test]
    fn base_theme_roundtrips_and_is_editable() {
        let base = Theme::base();
        let json = base.to_json();
        // El fichero base es legible: claves en español y colores #rrggbb.
        assert!(json.contains("\"nombre\": \"GodRemote Oscuro\""));
        assert!(json.contains("\"texto_sobre_acento\": \"#ffffff\""));
        assert!(json.contains("\"rojo_brillante\""));
        assert_eq!(Theme::from_json(&json).unwrap(), base);
        // Todos los integrados sobreviven a exportar e importar.
        for theme in Theme::builtins() {
            assert_eq!(Theme::from_json(&theme.to_json()).unwrap(), theme);
        }
    }

    #[test]
    fn partial_and_invalid_files() {
        // Un tema parcial hereda el resto del tema base.
        let t = Theme::from_json(
            r##"{"nombre":"Mío","interfaz":{"acento":"#ff0000"},"letra":{"terminal":999}}"##,
        )
        .unwrap();
        assert_eq!(t.ui.accent, Rgb([255, 0, 0]));
        assert_eq!(t.ui.background, Theme::base().ui.background);
        assert_eq!(t.terminal, Theme::base().terminal);
        assert_eq!(t.fonts.terminal, 48.0); // se limita a un máximo razonable
        // Errores comprensibles.
        let e = Theme::from_json(r##"{"nombre":"x","interfaz":{"acento":"azul"}}"##).unwrap_err();
        assert!(format!("{e}").contains("color no válido «azul»"), "{e}");
        let e =
            Theme::from_json(r##"{"nombre":"x","interfaz":{"acentoo":"#000000"}}"##).unwrap_err();
        assert!(format!("{e}").contains("acentoo"), "{e}");
        assert!(Theme::from_json("{").is_err());
        assert!(Theme::from_json(r#"{"nombre":"   "}"#).is_err());
    }

    #[test]
    fn older_themes_keep_their_look() {
        // Un tema guardado antes de que existieran las medidas nuevas: las
        // que dependían de la letra y del espaciado se derivan de ellos.
        let t = Theme::from_json(
            r##"{"nombre":"Viejo","letra":{"interfaz":18,"terminal":16},
                 "forma":{"redondeo":2,"espaciado":12}}"##,
        )
        .unwrap();
        assert_eq!(
            (t.fonts.heading, t.fonts.small, t.fonts.button),
            (26.0, 13.5, 18.0)
        );
        assert_eq!(t.fonts.terminal_line_height, 1.0);
        assert_eq!((t.shape.spacing, t.shape.spacing_y), (12.0, 6.0));
        assert_eq!(
            (t.shape.button_padding_x, t.shape.button_padding_y),
            (12.0, 3.0)
        );
        assert_eq!(t.shape.row_height, Shape::default().row_height);
        assert_eq!(t.backdrop, Backdrop::default());
        // Una vez guardado, las medidas quedan escritas y no cambian.
        let json = t.to_json();
        assert!(json.contains("\"titulos\": 26.0"), "{json}");
        assert!(json.contains("\"interlineado_terminal\": 1.0"), "{json}");
        assert!(json.contains("\"fuente_terminal\": \"\""), "{json}");
        assert!(
            json.contains("\"relleno_botones_horizontal\": 12.0"),
            "{json}"
        );
        assert!(json.contains("\"fondo_terminal\""), "{json}");
        assert_eq!(Theme::from_json(&json).unwrap(), t);
    }

    #[test]
    fn sizes_spacing_and_backdrop_are_configurable() {
        let t = Theme::from_json(
            r##"{"nombre":"Amplio",
                 "letra":{"titulos":30,"botones":11,"interlineado_terminal":9,
                          "fuente_terminal":"  JetBrains Mono  ",
                          "separacion_letras_terminal":2,"barra_servidor":10},
                 "forma":{"separacion_vertical":0,"relleno_botones_vertical":10,
                          "altura_filas":30,"margen_terminal":12},
                 "fondo_terminal":{"tipo":"texto","texto":"PRODUCCIÓN","opacidad":250,
                                   "color":"#ff0000","giro":-30,"repetir":true}}"##,
        )
        .unwrap();
        assert_eq!((t.fonts.heading, t.fonts.button), (30.0, 11.0));
        // Fuera de rango se recorta.
        assert_eq!(t.fonts.terminal_line_height, 2.5);
        assert_eq!(t.fonts.terminal_letter_spacing, 2.0);
        assert_eq!(t.fonts.terminal_family, "JetBrains Mono");
        assert_eq!(t.fonts.ui_family, "");
        // Un cero explícito se respeta: no es «automático».
        assert_eq!(t.shape.spacing_y, 0.0);
        assert_eq!((t.shape.button_padding_y, t.shape.row_height), (10.0, 30.0));
        assert_eq!(t.backdrop.kind, crate::backdrop::BackdropKind::Text);
        assert_eq!(t.backdrop.opacity, 100.0);
        assert!(t.backdrop.repeat && t.backdrop.is_visible());
        // Las medidas llegan al terminal.
        let applied = Applied::from_theme(&t);
        assert_eq!(applied.server_bar_font, 10.0);
        assert_eq!(applied.terminal.line_height, 2.5);
        assert_eq!(applied.terminal.padding, 12.0);
        assert_eq!(applied.terminal.backdrop.text, "PRODUCCIÓN");
        // Un fondo mal escrito se rechaza con un mensaje que lo señala.
        let e =
            Theme::from_json(r##"{"nombre":"x","fondo_terminal":{"tipo":"video"}}"##).unwrap_err();
        assert!(format!("{e}").contains("video"), "{e}");
    }

    #[test]
    fn store_import_export_edit_delete() {
        let dir = tempfile::tempdir().unwrap();
        let themes_dir = dir.path().join("themes");
        let mut store = ThemeStore::load(&themes_dir);
        assert_eq!(store.names().len(), Theme::builtins().len());

        // Descargar la base, modificarla fuera y subirla.
        let exported = dir.path().join("base.json");
        export(&Theme::base(), &exported).unwrap();
        let edited = std::fs::read_to_string(&exported)
            .unwrap()
            .replace("#005c80", "#aa00ff");
        std::fs::write(&exported, edited).unwrap();
        // Tiene el mismo nombre que un integrado: se importa con otro nombre.
        let name = store.import(&exported).unwrap();
        assert_eq!(name, "GodRemote Oscuro 2");
        assert_eq!(store.get(&name).unwrap().ui.accent, Rgb::hex(0xaa00ff));
        assert!(!store.is_builtin(&name));

        // Persiste en disco.
        let reloaded = ThemeStore::load(&themes_dir);
        assert!(reloaded.exists(&name) && reloaded.load_errors.is_empty());

        // Renombrar y editar.
        let mut theme = store.get(&name).unwrap().clone();
        theme.name = "Morado".into();
        store.save_user(theme, Some(&name)).unwrap();
        assert!(store.exists("Morado") && !store.exists(&name));
        assert_eq!(std::fs::read_dir(&themes_dir).unwrap().count(), 1);

        // No se puede pisar un integrado ni duplicar un nombre.
        let mut clash = Theme::base();
        assert!(store.save_user(clash.clone(), None).is_err());
        clash.name = "Morado".into();
        assert!(store.save_user(clash, None).is_err());
        assert!(store.delete_user(BASE_NAME).is_err());

        store.delete_user("Morado").unwrap();
        assert!(!store.exists("Morado"));
        assert_eq!(std::fs::read_dir(&themes_dir).unwrap().count(), 0);

        // Ficheros que no son temas se rechazan con un mensaje claro.
        let bad = dir.path().join("malo.json");
        std::fs::write(&bad, "esto no es JSON").unwrap();
        assert!(format!("{:#}", store.import(&bad).unwrap_err()).contains("no es válido"));
        assert!(store.import(&dir.path().join("no-existe.json")).is_err());

        // Un fichero roto en la carpeta no impide cargar los demás.
        std::fs::create_dir_all(&themes_dir).unwrap();
        std::fs::write(themes_dir.join("roto.json"), "{").unwrap();
        let mut reloaded = ThemeStore::load(&themes_dir);
        assert_eq!(reloaded.load_errors.len(), 1);
        // Y guardar uno que se llame igual no lo pisa: antes se aparta (y
        // apartado ya no cuenta como tema).
        let theme = Theme {
            name: "roto".into(),
            ..Theme::base()
        };
        reloaded.save_user(theme.clone(), None).unwrap();
        let copies = crate::damaged::copies(&themes_dir);
        assert_eq!(copies.len(), 1);
        let kept = std::fs::read_to_string(themes_dir.join(&copies[0])).unwrap();
        assert_eq!(kept, "{");
        let again = ThemeStore::load(&themes_dir);
        assert!(again.exists("roto") && again.load_errors.is_empty());
        // El que ya es suyo se guarda encima, como siempre.
        reloaded.save_user(theme, Some("roto")).unwrap();
        assert_eq!(std::fs::read_dir(&themes_dir).unwrap().count(), 2);
    }

    /// Dos nombres que solo se distinguen en signos (o en mayúsculas, en
    /// Windows y macOS) son el mismo fichero: cambiar uno por otro no lo borra.
    #[test]
    fn a_theme_renamed_into_its_own_file_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let named = |name: &str| Theme {
            name: name.into(),
            ..Theme::base()
        };
        let on_disk = || {
            let store = ThemeStore::load(dir.path());
            assert!(store.load_errors.is_empty(), "{:?}", store.load_errors);
            assert!(crate::damaged::copies(dir.path()).is_empty());
            store.user.into_iter().map(|t| t.name).collect::<Vec<_>>()
        };
        let mut store = ThemeStore::load(dir.path());
        store.save_user(named("Mi tema"), None).unwrap();
        // En la ventana de temas…
        let mut now = "Mi tema";
        for next in ["Mi.tema", "mi.Tema", "MI TEMA", "Otro"] {
            store.save_user(named(next), Some(now)).unwrap();
            assert_eq!(on_disk(), [next]);
            now = next;
        }
        // …y como llega de otro equipo: primero el nuevo y luego se quita el
        // que ya no está.
        for next in ["Mi tema", "Mi·tema", "mi_Tema"] {
            store.save_user(named(next), None).unwrap();
            store.delete_user(now).unwrap();
            assert_eq!(on_disk(), [next]);
            now = next;
        }
        store.delete_user(now).unwrap();
        assert!(on_disk().is_empty());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn settings_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        assert_eq!(Settings::load(&path).theme, BASE_NAME);
        let s = Settings {
            theme: "Nord".into(),
            theme_auto: false,
            theme_light: "Solarized Oscuro".into(),
            theme_dark: "Dracula".into(),
            server_bar: ServerBar {
                interval: 30,
                disks: vec!["/".into(), "/home".into()],
                ..Default::default()
            },
            rdp_embedded: false,
            rdp_keyboard: "es".into(),
            log: crate::session_log::LogSettings {
                always: true,
                folder: "~/registros".into(),
                timestamps: true,
                record_always: true,
            },
            reconnect: false,
            reconnect_attempts: 3,
            restore_tabs: true,
            startup_workspace: Some(uuid::Uuid::new_v4()),
            editor: "code -w".into(),
            proxy: crate::proxy::ProxySettings {
                kind: crate::proxy::ProxyKind::Socks5,
                host: "proxy.empresa".into(),
                port: 1080,
                username: "ana".into(),
                exceptions: ".interno, 10.".into(),
            },
            net_profiles: vec![crate::net_profile::NetProfile {
                name: "Oficina".into(),
                proxy: crate::proxy::ProxySettings {
                    kind: crate::proxy::ProxyKind::Http,
                    host: "netskope.empresa".into(),
                    port: 8080,
                    username: "ana".into(),
                    exceptions: ".interno".into(),
                },
                jumps: vec![uuid::Uuid::new_v4()],
                agent: Some(crate::net_profile::AgentSetup {
                    choice: crate::agent::AgentChoice::OpenSsh,
                    path: "~/.1password/agent.sock".into(),
                }),
                view: Some(uuid::Uuid::new_v4()),
                detect: crate::net_profile::Detect {
                    domains: "corp.empresa.com".into(),
                    wifi: "Empresa-WiFi".into(),
                    resolves: "intranet.empresa.com".into(),
                },
                ..crate::net_profile::NetProfile::default()
            }],
            net_profile: Some(uuid::Uuid::new_v4()),
            net_detect: true,
            local_shell: "pwsh.exe -NoLogo".into(),
            vault_autolock: 0,
            vault_os_unlock: true,
            app_shortcuts: false,
            keyboard: crate::keymap::KeyboardSettings {
                custom: [
                    ("cerrar_pestana".to_string(), vec!["Ctrl+W".to_string()]),
                    ("paleta".to_string(), vec![]),
                ]
                .into(),
                right_click_paste: true,
                copy_on_select: true,
                word_chars: "-_./".into(),
            },
            option_key: crate::keymap::OptionKey::Meta,
            confirm_paste: false,
            confirm_close: false,
            check_updates: false,
            install_updates: false,
            language: crate::i18n::Language::English,
            dashboard: crate::dashboard::DashboardSettings {
                interval: 30,
                max_connections: 8,
                trend: crate::dashboard::TrendMetric::Load,
                trend_minutes: 60,
                notify: false,
                thresholds: crate::dashboard::Thresholds {
                    cpu: 75.0,
                    load: 0.0,
                    sustained: 5,
                    memory: 80.0,
                    disk: 95.0,
                    unreachable: false,
                },
                checks: vec![crate::checks::Check {
                    name: "cola".into(),
                    command: "ls /var/spool/cola | wc -l".into(),
                    every: 60,
                    timeout: 10,
                    pass: crate::checks::Pass::Below,
                    value: 100.0,
                    failures: 3,
                    enabled: false,
                    ..crate::checks::Check::new(Some(uuid::Uuid::new_v4()))
                }],
                background: true,
            },
            agent: crate::agent::AgentChoice::Pageant,
            x_server: XServerSettings {
                embedded: !cfg!(windows),
                listen_local: true,
                windows: true,
            },
            activity_notice: false,
            system_notices: crate::system_notice::SystemNotices {
                enabled: false,
                only_unfocused: false,
                command_done: false,
                trigger: true,
                check_failed: false,
                transfer_done: true,
                disconnected: false,
            },
            highlight: crate::highlight::Highlight {
                enabled: false,
                links: false,
                rules: vec![crate::highlight::Rule::new(
                    "grave",
                    crate::highlight::HlColor::Magenta,
                )],
            },
            link_click: false,
            triggers: crate::triggers::TriggerSettings {
                rules: vec![crate::triggers::Trigger {
                    name: "Confirmar".into(),
                    pattern: "[y/N]".into(),
                    send: Some("y\n".into()),
                    scope: crate::triggers::Scope::Session(uuid::Uuid::new_v4()),
                    ..Default::default()
                }],
                long_command: crate::triggers::LongCommand {
                    enabled: false,
                    seconds: 90,
                    bell: true,
                },
            },
            history: crate::cmd_history::HistorySettings {
                enabled: false,
                max_per_host: 200,
                excluded: vec!["local".into()],
            },
            single_window: false,
            local_bookmarks: vec![crate::sftp::bookmarks::Bookmark {
                path: "/home/ana/proyectos".into(),
                name: "Proyectos".into(),
            }],
            bitwarden_cli: "~/.npm-global/bin/bw".into(),
            ssh_agent_path: "~/.bitwarden-ssh-agent.sock".into(),
            term_integration: crate::terminal::Integration {
                clipboard: crate::terminal::osc::ClipboardPolicy::Ask,
                result_marks: false,
            },
            term_images: false,
            tree_marks: false,
            // Lo contrario de lo de fábrica en cada sistema.
            integrated_titlebar: !cfg!(windows),
            keepalive: crate::keepalive::Keepalive {
                interval: 15,
                max: 0,
            },
            top_bar: {
                use crate::menu_layout::{Entry, MenuLayout};
                let mut layout = MenuLayout::default();
                let group = layout
                    .add(&[], Entry::group("Configuraciones", "⚙", vec![]))
                    .unwrap();
                layout.move_entry(&[8], &group, 0).unwrap();
                layout.add(&[10], Entry::action("bloquear_baul")).unwrap();
                layout.set_hidden(&[3], true).unwrap();
                layout
            },
            settings_category: "terminal".into(),
            browser: crate::browser::BrowserSettings {
                program: "/usr/bin/chromium".into(),
                no_address_bar: true,
            },
            follow_lines: 1_000,
            presentation: true,
            copy_tasks: vec![crate::sftp::schedule::CopyTask {
                name: "copia nocturna".into(),
                host: Some(uuid::Uuid::new_v4()),
                remote: "/var/datos".into(),
                local: "~/copias".into(),
                direction: crate::sftp::schedule::Direction::Download,
                delete: true,
                every: 720,
                ..crate::sftp::schedule::CopyTask::new()
            }],
        };
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
    }

    /// Cómo se abren los enlaces va en su propia clave, de primer nivel: una
    /// versión que no la conozca la conserva al sincronizar, y dentro de
    /// «resaltado» la perdería. Si falta, con un clic.
    #[test]
    fn opening_links_with_a_click_has_its_own_key() {
        const KEY: &str = "enlaces_con_un_clic";
        let json = serde_json::to_value(Settings::default()).unwrap();
        assert_eq!(json[KEY], true);
        assert!(json["resaltado"].is_object() && json["resaltado"].get(KEY).is_none());
        let before: Settings = serde_json::from_str("{}").unwrap();
        assert!(before.link_click);
        let off: Settings = serde_json::from_str(&format!(r#"{{"{KEY}": false}}"#)).unwrap();
        assert!(!off.link_click);
    }

    #[test]
    fn theme_follows_the_system_when_asked_to() {
        let mut s = Settings::default();
        // De fábrica: automático, con los dos temas de la casa.
        assert!(s.theme_auto);
        assert_eq!(s.active_theme(Some(true)), BASE_NAME);
        assert_eq!(s.active_theme(Some(false)), LIGHT_NAME);
        // Si no se sabe cómo está el sistema, el elegido a mano.
        assert_eq!(s.active_theme(None), BASE_NAME);
        let builtins = Theme::builtins();
        let find = |name: &str| builtins.iter().find(|t| t.name == name).unwrap();
        assert!(find(BASE_NAME).dark && !find(LIGHT_NAME).dark);

        // Elegir un tema lo guarda para el modo en que está el sistema.
        s.choose_theme("Nord", Some(true));
        assert_eq!(
            (
                s.theme_dark.as_str(),
                s.theme_light.as_str(),
                s.theme.as_str()
            ),
            ("Nord", LIGHT_NAME, BASE_NAME)
        );
        s.choose_theme("Papel", Some(false));
        assert_eq!(s.active_theme(Some(false)), "Papel");
        assert_eq!(s.active_theme(Some(true)), "Nord");
        s.choose_theme("Dracula", None);
        assert_eq!(s.active_theme(None), "Dracula");

        // Sin el modo automático manda siempre el elegido a mano.
        s.theme_auto = false;
        for system in [Some(true), Some(false), None] {
            assert_eq!(s.active_theme(system), "Dracula");
        }
        s.choose_theme("Nord", Some(false));
        assert_eq!(
            (s.theme.as_str(), s.theme_light.as_str()),
            ("Nord", "Papel")
        );

        // Los cambios de nombre se siguen y lo que desaparece se repone.
        s.rename_theme("Nord", "Norte");
        assert_eq!(
            (s.theme.as_str(), s.theme_dark.as_str()),
            ("Norte", "Norte")
        );
        s.fix_themes(|name| name == "Norte");
        assert_eq!(
            (
                s.theme.as_str(),
                s.theme_light.as_str(),
                s.theme_dark.as_str()
            ),
            ("Norte", LIGHT_NAME, "Norte")
        );
        s.fix_themes(|_| false);
        assert_eq!(
            (
                s.theme.as_str(),
                s.theme_light.as_str(),
                s.theme_dark.as_str()
            ),
            (BASE_NAME, LIGHT_NAME, BASE_NAME)
        );
    }

    #[test]
    fn settings_from_before_keep_a_chosen_theme() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        // Quien eligió un tema antes de que existiera el modo automático lo
        // conserva…
        std::fs::write(&path, r#"{"tema": "Dracula", "reconectar": false}"#).unwrap();
        let chosen = Settings::load(&path);
        assert!(!chosen.theme_auto && !chosen.reconnect);
        assert_eq!(chosen.active_theme(Some(false)), "Dracula");
        // …y quien seguía con el de fábrica pasa a seguir al sistema.
        for old in [r#"{"tema": "GodRemote Oscuro"}"#, "{}"] {
            std::fs::write(&path, old).unwrap();
            let factory = Settings::load(&path);
            assert!(factory.theme_auto, "{old}");
            assert_eq!(factory.active_theme(Some(false)), LIGHT_NAME);
        }
        // Lo que ya se guardó con la opción se respeta tal cual.
        for (saved, auto) in [
            (r#"{"tema": "Dracula", "tema_automatico": true}"#, true),
            (
                r#"{"tema": "GodRemote Oscuro", "tema_automatico": false}"#,
                false,
            ),
        ] {
            std::fs::write(&path, saved).unwrap();
            assert_eq!(Settings::load(&path).theme_auto, auto, "{saved}");
        }
        // Un fichero ilegible no impide arrancar, pero se sabe que lo es.
        for bad in ["{", r#"{"reconectar": "quizá"}"#] {
            std::fs::write(&path, bad).unwrap();
            assert_eq!(Settings::load(&path), Settings::default());
            assert!(Settings::read(&path).is_err(), "{bad}");
        }
        // Las tareas y las comprobaciones que no se entienden se dejan fuera,
        // y se cuentan.
        let task = serde_json::json!({
            "equipo": uuid::Uuid::new_v4(),
            "carpeta_servidor": "/srv",
            "carpeta_local": "~/srv"
        });
        let partly = serde_json::json!({
            "copias_programadas": [task, {"cada_minutos": "mucho"}, 7],
            "panel_estado": {"comprobaciones": {"0": "ninguna"}}
        });
        std::fs::write(&path, partly.to_string()).unwrap();
        let (settings, left) = Settings::read(&path).unwrap();
        assert_eq!((settings.copy_tasks.len(), left), (1, 3));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(Settings::read(&path).unwrap(), (Settings::default(), 0));
    }
}
