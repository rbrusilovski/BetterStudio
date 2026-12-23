# Skill fixtures

Small skill packages and a lock file in the format of [decision 0019](../../docs/decisions/0019-skill-package-and-lock.md) (roadmap 2B). They are test data, not skills to use: nothing in them has been tried, and their one outside source is made up.

| Fixture | What it's for |
|---|---|
| `small-fixture` | The least a package can be: an entry page, no tools, no needs. |
| `full-fixture` | Every field and every kind of part: tools, needs, another skill, an outside source with its license text, and each file ending. |
| `betterstudio.lock.json` | A lock file with both, one of them updated once. Its checksums are the packages' own, and `previous` is made up. |

`SHA256SUMS` has each package's checksum, from the command on the [format page](../../docs/survey/2B-skill-format/README.md#files), not from our code:

```sh
cd full-fixture && find . -type f | sed 's|^\./||' | LC_ALL=C sort | xargs sha256sum | sha256sum
```

After a change to a package, update `SHA256SUMS` and the lock file by hand.

**The bad packages** are in [`toolkit/skill-package/tests/bad_packages.rs`](../../toolkit/skill-package/tests/bad_packages.rs). Each is `full-fixture` with one change, made in a temporary folder: Git can't carry a link, a wrong line ending or a name Windows can't hold to every computer.
