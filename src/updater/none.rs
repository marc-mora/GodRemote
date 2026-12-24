//! Sin el aviso de versiones (la edición «SSH reforzada») no se baja ni se
//! instala nada: de `crate::updater` solo queda lo que llama `main`, que no
//! hace nada.

/// Al cerrarse la ventana no hay nada que instalar.
pub fn finish(_pid: u32) {}
