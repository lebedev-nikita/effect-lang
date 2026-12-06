# Effect Lang for VS Code

Highlights `.effect` files and lets the TypeScript 7 language server type-check them through the
Effect Lang content mapper.

Requirements:

- The [TypeScript 7 extension](https://marketplace.visualstudio.com/items?itemName=TypeScriptTeam.native-preview).
- A trusted workspace whose `tsconfig.json` lists the content mapper:

  ```json
  "contentMappers": [{ "package": "@effect-lang/content-mapper", "extensions": [".effect"] }]
  ```

VS Code asks for permission to run the content mapper the first time.
