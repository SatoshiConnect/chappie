"""Minimal Gymnasium-compatible spaces (no gymnasium dependency required).

The classes expose the subset of the Gymnasium space API used by the learning
stack: ``shape``, ``dtype``, ``low``, ``high``, ``sample()``, ``contains()``.
When the optional ``gymnasium`` package is installed, the environment can be
registered there too; the core stack only needs numpy.
"""
from __future__ import annotations

import numpy as np


class Box:
    """Bounded continuous space, Gymnasium-compatible."""

    def __init__(self, low, high, shape=None, dtype=np.float32, seed=None):
        low = np.asarray(low, dtype=np.float64)
        high = np.asarray(high, dtype=np.float64)
        if shape is None:
            if low.shape != high.shape:
                raise ValueError("low and high must have the same shape")
            shape = low.shape
        shape = tuple(shape)
        self.low = np.broadcast_to(low, shape).astype(dtype)
        self.high = np.broadcast_to(high, shape).astype(dtype)
        self.shape = shape
        self.dtype = np.dtype(dtype)
        self._rng = np.random.default_rng(seed)

    def seed(self, seed=None):
        self._rng = np.random.default_rng(seed)

    def sample(self):
        return self._rng.uniform(self.low, self.high).astype(self.dtype)

    def contains(self, x) -> bool:
        arr = np.asarray(x)
        if arr.shape != self.shape:
            return False
        if not np.all(np.isfinite(arr)):
            return False
        return bool(np.all(arr >= self.low - 1e-6) and np.all(arr <= self.high + 1e-6))

    def __repr__(self):
        return f"Box(shape={self.shape}, dtype={self.dtype})"


class Discrete:
    """Finite discrete space, Gymnasium-compatible."""

    def __init__(self, n: int, seed=None):
        if int(n) != n or n <= 0:
            raise ValueError("n must be a positive integer")
        self.n = int(n)
        self.shape = ()
        self.dtype = np.dtype(np.int64)
        self._rng = np.random.default_rng(seed)

    def seed(self, seed=None):
        self._rng = np.random.default_rng(seed)

    def sample(self):
        return int(self._rng.integers(0, self.n))

    def contains(self, x) -> bool:
        try:
            return int(x) == x and 0 <= int(x) < self.n
        except (TypeError, ValueError):
            return False
