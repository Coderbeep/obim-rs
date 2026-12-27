# A night at the observatory

The best view of **Saturn’s rings** was just after dusk. We used the *small refractor* and sketched the view in [[Observations/December|December’s log]].

## Before the next visit

- [x] Clean the eyepieces
- [ ] Pack the red torch and a spare battery
- [ ] Check the [weather forecast](https://www.meteoblue.com/)

> Give your eyes twenty minutes to adapt to the dark.

## Lens notes

Magnification is the ratio $M = \frac{f_o}{f_e}$ of the two focal lengths.

| Eyepiece | Magnification | Best for |
| :--- | ---: | :--- |
| 25 mm | 32× | Star fields |
| 10 mm | 80× | The Moon |
| 5 mm | 160× | Planets |

### Quick calculation

```rust
fn magnification(objective: f64, eyepiece: f64) -> f64 {
    objective / eyepiece
}
```

---

The field of view is approximately

$$
\theta_{\mathrm{true}} \approx \frac{\theta_{\mathrm{apparent}}}{M}
$$

Record the result in `observations.md` before packing up.
