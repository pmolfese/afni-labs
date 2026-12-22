"""Build the offline surface lesson data. Optionally run the corresponding SUMA programs."""
import argparse
import json
import math
from pathlib import Path
from subprocess import check_output

SITE = Path(__file__).resolve().parents[1]
DATA = SITE.parent / "crates/afni-io/tests/data/surface"
EXAMPLES = SITE / "target/debug/examples"
GII = DATA / "ico_ascii.gii"
# C location, matching Rust item, lesson and scope. Lines refer to AFNI 67fbf5a0e.
MAPPINGS = [
    ("SUMA_Load_Surface_Object","SUMA/SUMA_Load_Surface_Object.c",758,"afni_io::surface_io::read_surface",10,"Read vertices and triangles. Check the coordinate frame before comparing XYZ between formats."),
    ("SUMA_LoadDset_s","SUMA/SUMA_DataSets.c",189,"afni_io::dset::DatasetReader::open_with_options",10,"Pass the full vertex count for sparse NIML and GIfTI data. Opening a file alone does not establish mesh correspondence."),
    ("SUMA_GetNodeRow_FromNodeIndex_s","SUMA/SUMA_DataSets.c",167,"afni_core::mapping::SampleMap::row_for_sample",10,"Lookup by vertex ID. The dense fallback in SUMA uses the maximum index, N_Node − 1. Missing vertices return −1 in C and None in Rust."),
    ("SUMA_GetNodeIndex_FromNodeRow_s","SUMA/SUMA_DataSets.c",152,"afni_core::dataset::Dataset::sample_for_row",10,"Walk the inverse mapping from a stored row to a vertex ID."),
    ("SUMA_GetDsetValInCol2","suma_datasets.c",8282,"afni_core::column::ColumnData::get_f64",10,"Select the column first, then index it with a stored row."),
    ("SUMA_Read_SpecFile","SUMA/SUMA_Load_Surface_Object.c",1730,"afni_io::spec::Spec::read",11,"Read a surface specification. Resolve paths relative to its location before loading either state."),
    ("SUMA_Load_Spec_Surf","SUMA/SUMA_Load_Surface_Object.c",3378,"afni_io::spec::Spec::resolve",11,"Resolve states with Spec::resolve, then load each geometry with read_surface."),
    ("SUMA_Search_Min_Dist","SUMA/SUMA_SphericalMapping.c",2614,"afni_core::mesh::SurfaceMesh::vertices",12,"For a small mesh scan coordinates and minimize Euclidean distance. SUMA searches a bounded segment and returns up to three candidates. This lesson takes the first."),
    ("SUMA_NodeNeighborMask","SUMA/SUMA_GeomComp.c",4974,"afni_core::topology::SurfaceTopology::within_rings",12,"The SUMA mask omits the seed. Include it explicitly to match Rust."),
    ("SUMA_getoffsets2","SUMA/SUMA_GeomComp.c",1837,"afni_core::mesh::NeighborhoodSearcher::within_distance",12,"SUMA propagates distances in layers. Rust uses Dijkstra’s algorithm on weighted mesh edges. Results can differ on irregular meshes."),
    ("SUMA_Make_Edge_List_eng","SUMA/SUMA_MiscFunc.c",7560,"afni_core::topology::SurfaceTopology::edges",12,"Building the Rust topology constructs the list of unique edges."),
    ("SUMA_Build_FirstNeighb","SUMA/SUMA_MiscFunc.c",8736,"afni_core::topology::SurfaceTopology::neighbors",12,"Get adjacent nodes from the validated topology. The order need not match SUMA."),
    ("SUMA_SurfaceMetrics_eng","SUMA/SUMA_Load_Surface_Object.c",4403,"afni_io::adapt::surface_to_core",12,"For edge searches, adapt the mesh to a SurfaceMesh with validated topology. Other SUMA metrics are separate operations."),
    ("MapIcosahedron","SUMA/SUMA_MapIcosahedron.c",263,"afni_core::icosahedron::map_surface",13,"Build a linear icosahedron, map it to a registered sphere, then reuse its rows for geometry and data."),
    ("SUMA_CreateIcosahedron","SUMA/SUMA_SphericalMapping.c",1030,"afni_core::icosahedron::linear_icosahedron",13,"Subdivide the original faces and reuse shared vertices in SUMA order."),
    ("SUMA_GetCenterOfSphereSurface","SUMA/SUMA_GeomComp.c",14137,"afni_core::icosahedron::suma_sphere_center",13,"Default native center for map_surface and map_from_std. Take coordinate medians of up to 500 four-point fits."),
    ("SUMA_SetSphereParams","SUMA/SUMA_Load_Surface_Object.c",5116,"afni_core::icosahedron::suma_sphere_center",13,"The Rust estimator returns only the center in GIfTI RAS mm. Pass extrema_sphere_center to map_surface_with_center or map_from_std_with_center for the previous fit."),
    ("SUMA_MapSurface","SUMA/SUMA_SphericalMapping.c",2585,"afni_core::icosahedron::map_surface",13,"Intersect each target ray with a native sphere.reg face. Each row stores three native IDs and weights."),
    ("SUMA_morphToStd","SUMA/SUMA_SphericalMapping.c",2814,"afni_core::icosahedron::MapRow::position_to_std",13,"Apply a row to native XYZ. Keep the target triangles for the resampled geometry."),
    ("SUMA_morphDsetToStd","SUMA/SUMA_SurfaceToSurface.c",808,"afni_core::icosahedron::MapRow::interpolate_to_std",13,"For mode 0, weight a continuous column in native vertex order. For mode 1, call nearest_to_std for each label."),
    ("SUMA_MorphInfo2M2M","SUMA/SUMA_SurfaceToSurface.c",13,"afni_core::icosahedron::MapRow::nearest_node",13,"SUMA moves the first maximum-weight node to slot zero. Rust returns its ID and preserves triangle order."),
    ("SUMA_M2M_interpolate","SUMA/SUMA_SurfaceToSurface.c",933,"afni_core::icosahedron::MapRow::nearest_to_std",13,"With useClosest enabled, copy the winning value. Use this for parcellations and masks (-NN_dset_map)."),
]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--compare', nargs=4, metavar=('DATA_C','MAP_C','SEARCH_C','NEAREST_C'), type=Path)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    names = ['surface_data', 'surface_map', 'vertex_search', 'nearest']
    paths = {row[0] for row in json.loads((SITE/'symbols.js').read_text().split('const symbols=')[1].rstrip(';\n'))}
    assert all(entry[3] in paths for entry in MAPPINGS)

    def run(which, *params):
        def rows(binary):
            lines = check_output([binary,*map(str,params)],text=True).splitlines()
            return [s.split() for s in lines if s.strip() and not s.startswith("Comment:")]
        rust = rows(EXAMPLES / names[which])
        if args.compare:
            c = rows(args.compare[which].resolve())
            if len(c)!=len(rust):
                raise ValueError((params,len(c),len(rust)))
            for a,b in zip(c,rust):
                if len(a)!=len(b) or any(abs(float(x)-float(y)) > 1e-5 for x,y in zip(a,b)):
                    raise ValueError((params,a,b))
        return rust

    for density in ('dense','sparse'):
        for fmt in ('niml','gii'):
            info,*rows=run(0,GII,DATA/f'{density}_asc.{fmt}.dset')
            assert list(map(int,info)) == ([42,80,11,2] if density=='sparse' else [42,80,42,3])
            assert len(rows)==42
            for i,row in enumerate(rows):
                assert int(row[0])==i
                assert int(row[1])==(i if density=='dense' else i//4 if i%4==0 else -1)
    states=run(1,DATA/'ico_states.spec')
    assert len(states)==42 and int(states[8][-1])==10
    near=[int(row[-1]) for row in states]
    hits={}
    for mode,limits in [('rings',range(1,4)),('mm',range(20,101,5))]:
        for limit in limits:
            rows=run(2,GII,mode,limit)
            assert len(rows)==42 and all(int(row[0])==i and str(i) in row[1:] for i,row in enumerate(rows))
            hits[f'{mode}-{limit}']=[[int(v) for v in row[1:]] for row in rows]
    for point in [(35,5,20),(0,0,0),(60,-60,30),(-25,0,-30),(10,45,-15)]:
        (row,)=run(3,DATA/'ico.asc',*point)
        d,v=min((math.dist(point,list(map(float,r[1:4]))),int(r[0])) for r in states)
        assert math.isclose(float(row[1]),d,abs_tol=1e-5) and int(row[0])==v
    result={'nearest':near,'hits':hits,'api':MAPPINGS}
    text='// Generated by tools/surfaces.py\nconst surfaceLab='+json.dumps(result,ensure_ascii=False,separators=(',',':'))+';\n'
    output=SITE/'surface-data.js'
    if args.check:
        assert output.read_text()==text,'refresh surface-data.js'
    else:
        output.write_text(text)
    print('Checked 4 node datasets, 42 state pairs, 840 neighborhoods and 5 XYZ queries.')


if __name__ == '__main__':
    main()
