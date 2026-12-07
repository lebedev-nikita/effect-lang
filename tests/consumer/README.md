# Consumer project

`just pack-test` copies this project to a temporary directory, installs the packed `@effect-lang/*` packages into it
from their tarballs, as a user installs them from npm, and checks each of them there: type checking through the
content mapper, the Vite plugin, the `effect-lang` command under Node and Bun, the formatting server, and the
skill's script.
