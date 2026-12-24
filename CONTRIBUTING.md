<img src="data/arcus.svg" width="72" height="72" alt="Arcus logo: a narrow arch beside a wide one">

# Contributing to Arcus

Thank you for your interest in Arcus! Here is how to get a change in, from the idea to the pull request.

> [!IMPORTANT]
> If you use AI, read the [AI policy](#ai-policy) before you open a pull request.

## 1. Start with an issue

- **You want to help:** look through the [open issues](https://github.com/dankdown10256/arcus/issues) and ask to take
  one. A maintainer will assign it to you.
- **You found a bug or have an idea:** open an issue, and say in it if you are ready to work on it yourself.

For a bug, give your system, your version of Arcus, and the steps that lead to it.

## 2. Get the code

Fork the repo, then clone your fork:

```sh
git clone https://github.com/<you>/arcus
cd arcus
```

The README explains [what you need to build Arcus](README.md#build-and-install),
[how to run it without installing it](README.md#run-without-installing) and [where things are](README.md#the-code).

## 3. Make your change

Work on a new branch, named after what it does:

```sh
git checkout -b fix/sidebar-on-hover
```

Branches and commits start with the kind of change, as in
[Conventional Commits](https://www.conventionalcommits.org):

| Kind | For | Commit message |
|---|---|---|
| `feat` | Something new | `feat(android): add private tabs` |
| `fix` | A bug | `fix(clipboard): make the copy buttons of websites work on Linux` |
| `perf` | Something faster or lighter | `perf: put idle tabs in eco and use less memory` |
| `chore` | The rest | `chore(readme): reorganize the readme` |

Text shown in the interface is written in English in the code. Add its French translation in
`crates/arcus-core/src/language.rs`. If you don't speak French, say so in the pull request.

## 4. Open a pull request

Try your change in Arcus, and run the tests:

```sh
cargo test -p arcus-core
```

Then push your branch and open a pull request on GitHub:

```sh
git push -u origin fix/sidebar-on-hover
```

In the description, link the issue, explain what changes, and say which systems you tried it on. Add a screenshot if the
interface changes.

## AI policy

Arcus isn't against AI, but it isn't a vibe-coded project either. You can use AI if you follow two rules:

1. **Say it.** Name the model you used in the commit message. You don't need a `Co-authored-by` line.
2. **Review it.** Read and understand all the code it wrote before you open the pull request.

If a maintainer sees that you didn't review the code, or that you hid the use of AI, the pull request will be closed
until you make a proper one that follows these guidelines.

---

Good luck, and thanks for contributing!
