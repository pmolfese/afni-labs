#include "mrilib.h"
#include "thd_niftiwrite.h"
#include <stdio.h>
#include <unistd.h>

int main(void) {
    char input[] = "fixtures/tilt+orig.HEAD";
    char output[] = "tilt-c.nii.gz";
    if (access(output, F_OK) == 0) return 1;

    THD_3dim_dataset *ds = THD_open_dataset(input);
    if (!ISVALID_DSET(ds)) return 1;
    niftiwr_opts_t opts = {.infile_name = output};
    int status = THD_write_nifti(ds, opts);
    DSET_delete(ds);
    if (status) return 1;

    // Reopen the serialized header to check both forms.
    nifti_image *n = nifti_image_read(output, 0);
    if (!n) return 1;
    printf("qform %d, sform %d\n",
           n->qform_code, n->sform_code);
    for (int r = 0; r < 3; ++r) {
        printf("q %.6f  s %.6f\n",
               n->qto_xyz.m[r][3],
               n->sto_xyz.m[r][3]);
    }
    nifti_image_free(n);
    return 0;
}
