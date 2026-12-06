Tailwind G14: a control center for the ASUS ROG Zephyrus G14 2023 (GA402X) on Debian 13.

**Install**

```sh
sudo apt install ./tailwind-g14_*_amd64.deb
sudo apt install ./tailwind-g14-kwin_*_amd64.deb   # Plasma 6 only (built for KWin 6.3.x)
sudo tailwind-g14 setup
```

Then restart once. See the [README](https://github.com/dash1101/tailwind-g14#readme) for what setup does, desktop support and how to undo everything, and [CHANGELOG.md](https://github.com/dash1101/tailwind-g14/blob/main/CHANGELOG.md) for the full feature list.

Built in a clean Debian 13 container by GitHub Actions; SHA256SUMS covers both packages.
