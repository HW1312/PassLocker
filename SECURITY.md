# Security

## Reporting a vulnerability

Please report vulnerabilities privately via **Security → Report a
vulnerability** in this repository, not in a public issue. Never send real
passwords, vault files or recovery keys. A vault with made-up data is enough.

Only the latest release receives security fixes.

## What counts

Anything that breaks a promise in the README under "What PassLocker protects
against", for example:

- reading or changing a vault without the master password or recovery key
- secrets ending up unencrypted in files, logs or the clipboard history
- the browser extension or the app handing a login to the wrong website, or to a
  program that you did not allow
- losing data while saving, restoring or importing
- release files that were not built from the published source code
- getting PassLocker to install an update that is not from this repository

Known limits, such as malware with admin rights, are listed in the README.
