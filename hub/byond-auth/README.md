# DMRun Hub BYOND Auth World

Minimal DreamMaker world used by `dmrun-auth-byond` to verify player BYOND ckeys
against `hub.byond.com:6001` when players click **BYOND 一键登录 / 绑定** on `https://auth.dmrun.org/`.

## Running

```sh
DMRUN_AUTH_DB=/var/lib/dmrun/hub/auth.sqlite \
DMRUN_AUTH_AUTO_VERIFY=1 \
dmrun run auth.dme --bind 127.0.0.1 --http 8386 --byond-native 8382 --auth-mode email
```
