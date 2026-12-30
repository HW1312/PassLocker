# Vault format, version 1

So that you can get at your data without PassLocker, this file describes
everything needed for decryption. Numbers are little endian.

| Offset | Length | Content |
| ---: | ---: | --- |
| 0 | 8 | `PASSLOCK` (ASCII) |
| 8 | 2 | format version, here `1` |
| 10 | 16 | vault ID, random |
| 26 | 4 | Argon2id: memory in KiB |
| 30 | 4 | Argon2id: passes |
| 34 | 4 | Argon2id: lanes |
| 38 | 32 | salt |
| 70 | 24 + 48 | password slot: nonce, encrypted vault key with tag |
| 142 | 24 + 48 | recovery slot, same structure |
| 214 | 24 | nonce of the content |
| 238 | rest | encrypted content with a 16-byte tag at the end |

## Keys

- **Vault key:** 32 random bytes. It encrypts the content and stays the same
  when the password changes.
- **Password key:** Argon2id (version 0x13, 32 bytes of output) over the master
  password as UTF-8 in Unicode NFC. It opens the password slot.
- **Recovery key:** 32 random bytes that open the second slot directly. It is
  printed as Base32 (RFC 4648, no padding) over the key + 3 check bytes. The
  check bytes are the start of
  SHA-256(`passlocker/recovery-checksum/v1` + key).

## Encryption

XChaCha20-Poly1305 with a fresh random nonce everywhere. Additional
authenticated data (AAD):

- password slot: `passlocker/v1/password-slot` + vault ID
- recovery slot: `passlocker/v1/recovery-slot` + vault ID
- content: the complete first 238 bytes of the file

## Content

JSON in UTF-8, padded with spaces to a multiple of 4096 bytes:
`{"entries": [{"id", "kind", "title", "favorite", "url", "more_urls", "username",
"password", "old_passwords", "notes", "otp", "fields", "files", "sources",
"group", "environment", "created_at", "updated_at", "deleted_at"}],
"auto_lock_minutes", "allow_screenshots", "check_updates", "browser_extension",
"trusted_browsers", "leave_codes_uncopied", "never_save", "generated"}`.
Except for `id`, `title`, `url`, `username`, `password`, `notes`, `created_at`
and `updated_at`, all of them are missing if they are not set. Without `kind` an
entry is a login. The other kinds, such as `card` or `ssh_key`, keep their content in
`fields`, a list of `{"label", "kind", "value"}` whose `kind` is `text`, `hidden`
or `block`. `old_passwords` is a list of `{"password", "replaced_at"}`, newest
first, at most 10. `files` is a list of `{"name", "content"}` with the content in
Base64 (RFC 4648). `more_urls` lists further websites of a login,
`trusted_browsers` the programs of the browsers that are always allowed, and
`leave_codes_uncopied` turns off copying one-time codes. `never_save` lists the websites for which the browser
extension does not offer to save logins, and `generated` the last passwords it
filled in, as `{"password", "website", "created_at"}`. `sources` is a list of `{"browser", "profile", "name"}`. Times are
seconds since 1970.
