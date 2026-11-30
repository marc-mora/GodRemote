// Registra una cuenta de pruebas en un servidor Vaultwarden por su API, con
// el cifrado que haría un cliente de Bitwarden: clave maestra PBKDF2-SHA256,
// clave del usuario (64 bytes al azar) cifrada «2.iv|ct|mac» con la clave
// maestra estirada (HKDF) y un par RSA cuya clave privada va cifrada con la
// del usuario. Solo para las pruebas de GodRemote (tests/bitwarden.rs).
//
// Uso: BW_TEST_PASSWORD=… node registrar.js URL CORREO

"use strict";
const crypto = require("crypto");

const [url, email] = process.argv.slice(2);
const password = process.env.BW_TEST_PASSWORD;
if (!url || !email || !password) {
  console.error("uso: BW_TEST_PASSWORD=… node registrar.js URL CORREO");
  process.exit(2);
}
const iterations = 600000;

// HKDF-Expand (sin la extracción): un solo bloque basta para 32 bytes.
function hkdfExpand(prk, info) {
  return crypto
    .createHmac("sha256", prk)
    .update(Buffer.concat([Buffer.from(info), Buffer.from([1])]))
    .digest();
}

// «2.iv|ct|mac»: AES-256-CBC con HMAC-SHA256 sobre iv y texto cifrado.
function encrypt(data, encKey, macKey) {
  const iv = crypto.randomBytes(16);
  const cipher = crypto.createCipheriv("aes-256-cbc", encKey, iv);
  const ct = Buffer.concat([cipher.update(data), cipher.final()]);
  const mac = crypto
    .createHmac("sha256", macKey)
    .update(Buffer.concat([iv, ct]))
    .digest();
  return `2.${iv.toString("base64")}|${ct.toString("base64")}|${mac.toString("base64")}`;
}

const masterKey = crypto.pbkdf2Sync(
  Buffer.from(password, "utf8"),
  Buffer.from(email.trim().toLowerCase(), "utf8"),
  iterations,
  32,
  "sha256",
);
const masterPasswordHash = crypto
  .pbkdf2Sync(masterKey, Buffer.from(password, "utf8"), 1, 32, "sha256")
  .toString("base64");
const userKey = crypto.randomBytes(64);
const protectedKey = encrypt(
  userKey,
  hkdfExpand(masterKey, "enc"),
  hkdfExpand(masterKey, "mac"),
);
const { publicKey, privateKey } = crypto.generateKeyPairSync("rsa", {
  modulusLength: 2048,
  publicKeyEncoding: { type: "spki", format: "der" },
  privateKeyEncoding: { type: "pkcs8", format: "der" },
});
const encryptedPrivateKey = encrypt(
  privateKey,
  userKey.subarray(0, 32),
  userKey.subarray(32, 64),
);

const body = {
  email,
  name: "Pruebas de GodRemote",
  masterPasswordHash,
  masterPasswordHint: null,
  key: protectedKey,
  kdf: 0,
  kdfIterations: iterations,
  keys: { publicKey: publicKey.toString("base64"), encryptedPrivateKey },
};

async function post(base, path, data) {
  const response = await fetch(base + path, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(data),
  });
  return { ok: response.ok, status: response.status, text: await response.text() };
}

(async () => {
  const base = url.replace(/\/+$/, "");
  // Lo de ahora: se pide la verificación del correo (sin servidor de correo
  // configurado, Vaultwarden devuelve el testigo en la respuesta) y se
  // termina el registro con él.
  const verification = await post(base, "/identity/accounts/register/send-verification-email", {
    email,
    name: body.name,
  });
  if (verification.ok && verification.text.trim()) {
    let token = verification.text.trim();
    try {
      token = JSON.parse(token);
    } catch (_) {
      // Viene sin comillas.
    }
    const finished = await post(base, "/identity/accounts/register/finish", {
      ...body,
      emailVerificationToken: token,
    });
    if (finished.ok) {
      console.log("registrada");
      return;
    }
    console.error(`register/finish: ${finished.status} ${finished.text}`);
    process.exit(1);
  }
  // Servidores de antes: el registro de una vez.
  let last = `send-verification-email: ${verification.status} ${verification.text}`;
  for (const path of ["/identity/accounts/register", "/api/accounts/register"]) {
    const response = await post(base, path, body);
    if (response.ok) {
      console.log("registrada");
      return;
    }
    last = `${path}: ${response.status} ${response.text.slice(0, 300)}`;
  }
  console.error(last);
  process.exit(1);
})().catch((e) => {
  console.error(String(e));
  process.exit(1);
});
