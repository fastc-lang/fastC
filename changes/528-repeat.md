`str::repeat` handles empty inputs immediately and reserves the full
output before copying. Oversized requests fail before multiplication.
