"""Small analytic controls for the deformation quality comparison."""
import unittest
import numpy as np

from compare_deformations import jacobians, quality, roundtrip


class Deformations(unittest.TestCase):
    def setUp(self):
        self.grid = np.array([[0., 2., 0.], [-1., 0., 0.], [0., 0., -3.]])
        self.ijk = np.moveaxis(np.indices((8, 7, 16)), 0, -1)
        self.mask = np.ones(self.ijk.shape[:-1], dtype=bool)

    def test_expansion_and_orientation(self):
        disp = (self.ijk * [0.2, -0.1, 0.5]) @ self.grid.T
        central, corners = jacobians(disp, self.grid)
        for j in (central, corners):
            np.testing.assert_allclose(j, 1.2*0.9*1.5, rtol=1e-6)

    def test_corner_fold_missed_by_central_differences(self):
        disp = np.zeros_like(self.ijk, dtype=float)
        disp[3] = self.grid[:, 0]*1.25
        values = quality(disp, self.grid, self.mask)
        self.assertEqual(values['nonpositive_J'], 0)
        self.assertEqual(values['cells_nonpositive'], 6*15)
        self.assertAlmostEqual(values['min_corner_J'], -0.25)

    def test_inverse_in_mm_and_boundary(self):
        d = np.zeros_like(self.ijk, dtype=float)
        d[:] = self.grid[:, 1]*0.5
        error, outside = roundtrip(d, -d, self.grid, self.mask)
        np.testing.assert_allclose(error, 0.)
        self.assertEqual(outside, 8*16)


if __name__ == '__main__':
    unittest.main()
