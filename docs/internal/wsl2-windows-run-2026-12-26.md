# WSL 2 service run on a real Windows machine — 2026-12-26

First measured run of the documented WSL 2 path (issue #206 remainder).
Machine: sherwood (Windows 11 Pro, Ryzen 9 9950X, 64 GB), distro
Ubuntu-24.04 (WSL 2, kernel 6.18.58.1-microsoft-standard-WSL2).
Binaries: both sides report `mash 0.4.2`; the WSL runtime is not in the
v0.4.2 release (it landed on main 2026-12-20 in 21ac639fc/0258b7f75,
after the 2026-12-08 release), so the run used post-feature main builds
on both sides. With the released 0.4.2 pair the start fails: the guest
check passes on the version string, then guest.sh calls
`mash services start --runtime native`, which the 0.4.2 Linux binary
rejects (usage error), and Windows reports "The WSL 2 service could not
complete start" (exit 11). The docs say to install the matching Linux
release; no release containing the WSL runtime exists yet.

## Timed steps

| Step | Result |
| --- | --- |
| Enable WSL 2 | Already enabled on this machine (default version 2); `wsl --status` check 0.04 s. A from-off timing needs a disable + reboot and was not taken. |
| Install a runtime (guest) | musl via apt 3 s; Linux 0.4.2 installer 4 s (release path); main-build pair copied into ~/.local/bin in 1.21 s. |
| First `mash services start --runtime wsl` | Guest service owner, PostgreSQL 19, Qdrant 1.20.0 and mash-server all up within the first minute; Windows saved ~/.mash/service/.env with MASH_RUNTIME=wsl, distro and user; loopback answered. The client process itself did not return cleanly to the SSH harness (its detached wsl.exe hold children keep the stdout pipe open), so no clean client wall-time is claimed for this step. |
| First `mash init` | Failed in 1.01 s, exit 9: "no supported agent history was found in its default location" — with `--config` pointed at a scratch file and `--no-agents --no-index`, in a non-interactive SSH session. A successful interactive init was not measured. |
| Start on an already-running service | Steps complete in 1.04 s wall ("The Mash service is ready. Starting it took 0 s"), then exit 9 — see the detach defect below. |
| Second start (auto, saved runtime) | 61.48 s wall; guest steps ready in 1 s, then the same detach error; Windows loopback did not answer after this start (curl code 000). |
| Stop | 1.01–1.04 s, exit 0, `{"outcome":"stopped"}` when no setup lock is held; one stop attempt during the post-detach-error window was refused with a conflict (exit 12, "Another command is setting up the Mash service"), which cleared by the next attempt. |
| Idle (60 s, empty history) | Guest: Qdrant RSS 176 MB, mash-server 48 MB, PostgreSQL 43 MB; guest VM 1,204 MB used of 30,859 MB. Windows vmmemWSL working set 2,184.5 MB (all distros). Service disk in guest: 444 MB. |

## Works-checks

- Runtime discovery: PASS — missing distro name gives "The distribution
  NoSuchDistro was not listed as WSL 2" (0.09 s, exit 9); docker-desktop
  is rejected with "Set MASH_WSL_DISTRO to the name of a non-Docker
  WSL 2 Linux distribution".
- Loopback reachability: PASS after the first start —
  http://127.0.0.1:8787/ answered HTTP 400 in ~3.5 ms from Windows
  (400 is the unauthenticated root response). FAIL after the second
  start that hit the detach defect (code 000).
- Profile paths / line endings: PASS — Windows profile at
  ~/.mash/service/.env (MASH_RUNTIME, MASH_WSL_DISTRO, MASH_WSL_USER,
  MASH_BIND_ADDRESS, MASH_PORT keys); guest state under
  ~/.mash/windows-service/.mash/service on the ext4 guest home; the
  guest .env is ASCII/LF with exactly one CR-bearing line.
- Keep-alive across Windows session exit: PASS — killing the client
  SSH session after the first start left the service answering.
- No-runtime messaging: PASS (see runtime discovery).
- Stop / uninstall: stop PASS (above). `mash uninstall` without --yes
  listed its plan and changed nothing ("Nothing was changed"),
  including the note that the WSL guest history is left in place;
  uninstall --yes was not run on this machine.

## Defect found: detach fails in non-interactive Windows sessions

After an otherwise successful start, the Windows client exits 9 with:
"The background process could not detach from this Windows session
(Access is denied. (os error 5)). Try a regular Windows terminal."
This was seen under Start-Process from an SSH session, on both a
start-on-running and a fresh second start. The guest service is left
running, but Windows loopback forwarding did not answer after the
second occurrence and a follow-up stop was refused while the setup
lock was held. Whether a regular interactive terminal hits the same
path is unmeasured; the message itself names that as the workaround.
