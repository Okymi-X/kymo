# Sample manifests

One example manifest per artifact kind the lab host supports. Copy the one that matches, rename
it to the manifest's own name, and edit it (`cp boot2root.json.example /etc/kymo-lab/manifests/my-box.json`).
Every field is explained by its own `_comment` (and `_comment_<field>` where one field needs more
detail). `kymo-lab check` validates a manifest after you install it.

| File | What it is for | Runtime |
| --- | --- | --- |
| `boot2root.json.example` | A virtual machine with two flags (user and root) written over SSH when a player starts it, HackTheBox style | `vm` |
| `container-with-login.json.example` | A container that needs a real login: sshd, sudo, a few services, with capabilities given back only for this image | `docker` |
| `vm-example.json.example` | A virtual machine attacked like any other box, no flag injection | `vm` |
| `vm-container-flag.json.example` | A virtual machine that runs a Docker container inside it, flags delivered into that container | `vm` |
| `dynamic-flag.json.example` | A container that receives its flag as the `FLAG` environment variable at start (for a service that reads the variable) | `docker` |
| `flag-server.json.example` | A container whose flag is a file already in the image (the sample `lab/flag-server` image) | `docker` |
| `page-source.json.example` | A container serving a static page, the flag found in the page source or a linked file | `docker` |
| `tcp-banner.json.example` | A container with one raw TCP service, answered with a client such as `nc` | `docker` |
| `judge-c.json.example`, `judge-cpp.json.example`, `judge-node.json.example`, `judge-python.json.example` | One image per language for a coding challenge (a `judge` block: compile, run, timeouts) | `docker` |
| `responder.json.example` | A machine players must fix, with a Verifier that releases the flag once every check passes | `vm` or `docker` |

`windows-winrm.json.example` is a Windows machine whose flags go in over WinRM: `"protocol": "winrm"`,
a `user`, and one of `password`, `password_file`, `nt_hash` or `nt_hash_file` (the NT hash works as
well as the password). Run `deploy/lab/windows/enable-winrm.ps1` in the machine before exporting it, and add `"https": true` (port 5986, encrypted); with `-Plain` it uses HTTP on 5985 and the manifest leaves `https` out.
Paths are `C:/...`; Windows has no Unix modes, so the mode only says whether the owner and every
local user may read the file.
