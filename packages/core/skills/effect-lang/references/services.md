# Services and layers

A `service` declares methods; a `layer` implements them. Code calls a method through the service name, and the call
adds the service to the caller's dependencies (the `R` of `Effect<A, E, R>`).

```effect
import { Effect, Layer, Ref } from "effect"

error NotFound { id: string }

struct User {
  id: string
  name: string
}

service Log {
  fn info(message: string)
}

service Users {
  fn find(id: string): User throws NotFound
  fn rename(id: string, name: string): User throws NotFound
}

layer LogConsole: Log {
  fn info(message) { console.log(message) }
}

layer UsersMemory(seed: User[]): Users {
  const store = Ref.make(new Map(seed.map((u) => [u.id, u])))!
  Log.info(`seeded ${seed.length} users`)!
  defer Log.info("users stopped")!

  const lookup = fn (id: string) {
    const user = Ref.get(store)!.get(id)
    if (!user) { throw new NotFound({ id }) }
    return user
  }

  fn find(id) { return lookup(id)! }

  fn rename(id, name) {
    const renamed = new User({ ...lookup(id)!, name })
    Ref.update(store, (m) => new Map(m).set(id, renamed))!
    return renamed
  }
}

fn renameAll(ids: string[], suffix: string) {
  return each (const id of ids) {
    const user = Users.find(id)!
    Users.rename(id, `${user.name}${suffix}`)!.name
  }
}

const UsersLive = UsersMemory([new User({ id: "1", name: "Ann" })]).pipe(Layer.provide(LogConsole))

export const main = renameAll(["1"], "!").pipe(Effect.provide(UsersLive), Effect.runPromise)
```

## Services

- A method signature is `fn name(params): Result throws Errors uses Services`. It has no body, so nothing is inferred:
  an omitted result type means `void`, an omitted `throws` means the method cannot fail, and an omitted `uses` means
  the method needs no service when it runs.
- Method names that collide with members of the generated class are rejected: `use`, `useSync`, `of`, `context`,
  `key`, `make`, `name`, `length`, `prototype`, `caller`, `arguments`, `apply`, `call`, `bind`, `toString`, `pipe`,
  `Service`, `Identifier`.

## Layers

- `layer L: S { … }` implements the service `S`. The body is effectful code that runs once, when the layer is built;
  it cannot `return`. Effects it runs, such as reading another service, become the layer's own dependencies.
- **Every named `fn` declared directly in the body is a method**, and parameter types come from the service. Every
  method of the service must be implemented. A helper is `const helper = fn (…) { … }`, or
  `const helper = fn helper(…) { … }` to run it in a span of its own. A method cannot have the name of a layer
  parameter or of a variable of the body, nor that of an import or a declaration of the module that the body uses: in
  the body, the name is the method. Rename the import with `as`.
- **A method that needs another service** gets it from the body, which runs once: `const log = Log!` in the body, then
  `log.info(…)!` in the method. The service becomes a dependency of the layer. Calling `Log.info(…)!` inside the method
  instead needs `uses Log` in the service's signature of that method.
- `defer` in a layer body runs when the layer shuts down.
- **A layer without parameters is a value**: wherever it is used, it is the same layer, and its service is built once.
- **A layer with parameters is a function.** Each call returns a new layer that builds its own service, so call it
  once, keep the result in a `const` and use that everywhere.
- Layers combine with Effect's `Layer` module: `Layer.mergeAll(A, B)`, `A.pipe(Layer.provide(B))`,
  `Layer.provideMerge`.

## Running a program

Provide every service the program uses, then run it at the edge:

```effect
import { Effect, Layer } from "effect"

const AppLive = Layer.mergeAll(UsersPg, OrdersPg)

export const start = () => main().pipe(Effect.provide(AppLive), Effect.runPromise)
```

A dependency that is not provided shows up as a `tsc` error at the `run` call, such as
`Type 'Users' is not assignable to type 'never'`.

## Called by a library

An ordinary callback is an arrow function. A callback that needs effects calls an `fn` through a runtime, one line
per entry point:

```effect
import { ManagedRuntime } from "effect"

export fn onMessage(name: string, replies: string[]) {
  replies.push(Greeter.greet(name)!)
}

export const listen = (emitter: EventEmitter, replies: string[]) => {
  const runtime = ManagedRuntime.make(GreeterLive)
  emitter.on("message", (name: string) => {
    runtime.runFork(onMessage(name, replies))
  })
  return runtime
}
```

A callback-style API is wrapped with `Effect.callback`:

```effect
import { Effect } from "effect"

fn nextTick(value: string) {
  return Effect.callback<string>((resume) => {
    setTimeout(() => resume(Effect.succeed(value)), 1)
  })!
}
```
