//! Integration tests for crossing/touching internal lines, edge-sharing closed shapes,
//! mesher integration, validation parity, curved-outline grading, and historical bit-identity
//! (v0.2.9 crossing lines, Step 2).

use fashioncraft::{
    agent_headless::{HeadlessOptions, HeadlessSession},
    fcraft,
    fitting::{self, FittingProject, mesh_signature},
    garment::{
        CompiledGarment, GarmentTemplate, curves,
        domain::{Hole, InternalLine},
        grading::{
            Grading, PanelRules, Rule,
            apply::{self, grade_polygon, template_in_size},
        },
        meshing::{self, MeshingSettings, RefineZone},
        polygon::PolygonPattern,
        presets::{self, GarmentKind},
        seam::{BoundaryRef, SeamSpec, Side},
        shapes2d::{self, InternalShapeKind},
        template::{LEGACY_TEMPLATE_FORMATS, Panel, Placement},
    },
    garment_spec::{self, Body, GarmentSpec},
    model::{Material, Pattern},
    ogc::{OgcWorld, topology::Topology},
    vbd::{VbdSettings, VbdSolver},
};
use glam::{DVec2, DVec3};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn rect_poly(width: f64, height: f64, meshing: MeshingSettings) -> PolygonPattern {
    PolygonPattern {
        points: vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(width, 0.0),
            DVec2::new(width, height),
            DVec2::new(0.0, height),
        ],
        edges: vec!["bottom".into(), "right".into(), "top".into(), "left".into()],
        subdivisions: 0,
        meshing: Some(meshing),
        curves: BTreeMap::new(),
        holes: vec![],
        lines: vec![],
        target_lengths: BTreeMap::new(),
        seam_allowances: BTreeMap::new(),
        notches: BTreeMap::new(),
        corner_treatments: BTreeMap::new(),
    }
}

fn line(id: &str, pts: &[(f64, f64)], closed: bool) -> InternalLine {
    InternalLine {
        id: id.into(),
        points: pts.iter().map(|&(x, y)| DVec2::new(x, y)).collect(),
        tangents: vec![DVec2::ZERO; pts.len()],
        closed,
        group: None,
    }
}

fn cw_hole(prefix: &str, x0: f64, y0: f64, x1: f64, y1: f64) -> Hole {
    Hole {
        points: vec![
            DVec2::new(x0, y0),
            DVec2::new(x0, y1),
            DVec2::new(x1, y1),
            DVec2::new(x1, y0),
        ],
        edges: vec![
            format!("{prefix}_left"),
            format!("{prefix}_top"),
            format!("{prefix}_right"),
            format!("{prefix}_bottom"),
        ],
    }
}

fn single_panel_template(poly: PolygonPattern, density: f64) -> GarmentTemplate {
    let mut t = presets::empty();
    t.version = 2;
    t.fabrics[0].properties.density = density;
    let fabric = t.fabrics[0].id.clone();
    t.panels.push(Panel {
        id: "p0".into(),
        name: "p0".into(),
        pattern: Pattern {
            width: 1.0,
            height: 1.0,
            nx: 1,
            ny: 1,
        },
        polygon: Some(poly),
        fabric,
        grain_degrees: 0.0,
        placement: Placement::default(),
        layout_2d: None,
        layout_rotation_degrees: 0.0,
        pins: vec![],
        pin_points: vec![],
        cutting: Default::default(),
    });
    t
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(s, "{b:02x}");
    }
    s
}

fn fixture_hashes(
    template: &GarmentTemplate,
    compiled: &CompiledGarment,
) -> (String, String, String, String) {
    let mut uv_h = Sha256::new();
    uv_h.update((compiled.mesh.uv.len() as u64).to_le_bytes());
    for p in &compiled.mesh.uv {
        uv_h.update(p.x.to_bits().to_le_bytes());
        uv_h.update(p.y.to_bits().to_le_bytes());
    }

    let mut tri_h = Sha256::new();
    tri_h.update((compiled.mesh.triangles.len() as u64).to_le_bytes());
    for t in &compiled.mesh.triangles {
        for v in t.vertices {
            tri_h.update((v as u64).to_le_bytes());
        }
    }

    let mut bnd_h = Sha256::new();
    bnd_h.update((compiled.panels.len() as u64).to_le_bytes());
    for panel in &compiled.panels {
        bnd_h.update((panel.id.len() as u64).to_le_bytes());
        bnd_h.update(panel.id.as_bytes());
        bnd_h.update((panel.boundaries.len() as u64).to_le_bytes());
        for (name, chain) in &panel.boundaries {
            bnd_h.update((name.len() as u64).to_le_bytes());
            bnd_h.update(name.as_bytes());
            bnd_h.update((chain.len() as u64).to_le_bytes());
            for &v in chain {
                bnd_h.update((v as u64).to_le_bytes());
            }
        }
    }

    let sig = mesh_signature(template, compiled).unwrap();
    (
        hex(&uv_h.finalize()),
        hex(&tri_h.finalize()),
        hex(&bnd_h.finalize()),
        sig,
    )
}

fn sorted_json_files(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "json"))
        .collect();
    out.sort();
    out
}

fn assert_manifold_and_ccw(mesh: &fashioncraft::model::Mesh) {
    assert!(!mesh.triangles.is_empty());
    let mut tris = Vec::with_capacity(mesh.triangles.len());
    for t in &mesh.triangles {
        let a = mesh.uv[t.vertices[0]];
        let b = mesh.uv[t.vertices[1]];
        let c = mesh.uv[t.vertices[2]];
        let signed = (b - a).perp_dot(c - a) * 0.5;
        assert!(
            signed > 1e-12,
            "triangle area must be > 1e-12 m² and CCW, got {signed}"
        );
        tris.push(t.vertices);
    }
    Topology::new(mesh.uv.len(), tris).expect("mesh must be 2-manifold for OGC");
}

fn mesh_edge_set(mesh: &fashioncraft::model::Mesh) -> BTreeSet<(usize, usize)> {
    let mut edges = BTreeSet::new();
    for t in &mesh.triangles {
        for k in 0..3 {
            let a = t.vertices[k];
            let b = t.vertices[(k + 1) % 3];
            edges.insert((a.min(b), a.max(b)));
        }
    }
    edges
}

fn assert_chain_connected_and_on_edges(
    chain: &[usize],
    edges: &BTreeSet<(usize, usize)>,
    label: &str,
) {
    assert!(chain.len() >= 2, "chain {label} too short");
    for pair in chain.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        assert_ne!(a, b, "degenerate duplicate vertex in chain {label}");
        assert!(
            edges.contains(&(a.min(b), a.max(b))),
            "chain {label} edge ({a}, {b}) is missing from triangulation"
        );
    }
}

fn chain_length(uv: &[DVec2], chain: &[usize]) -> f64 {
    chain.windows(2).map(|w| uv[w[0]].distance(uv[w[1]])).sum()
}

/// Golden regression guard: every valid fixture in `examples/templates/*.json`,
/// `tests/fixtures/rewrite/*.json`, basic presets, `garment_spec` presets, and the
/// `LegacyDisjointWithFallback` near-miss fixtures takes the unmodified legacy meshing path and
/// produces a mesh bit-identical (`uv` bits, triangles, boundaries, `mesh_signature`) to calling
/// `triangulate_domain_legacy` directly on every platform. On Linux x86-64, where the `71da698`
/// golden hashes were recorded, every fixture is also pinned against the recorded SHA-256 table.
#[test]
fn historical_fixtures_mesh_bit_identically() {
    // Recorded SHA-256 hashes from base commit `71da698` (`v029-base`) are gated to Linux x86-64
    // because platform libm differences (`sin`/`cos`/`atan2`/`pow` during `garment_spec` drafting
    // and metric transforms) can shift floats by 1 ULP between OS/arch toolchains (e.g. macOS
    // arm64 vs Linux x86-64 vs Windows) and flip a Delaunay edge on a few `garment_spec` pieces
    // even when base `71da698` and this branch produce bit-identical meshes on that platform.
    // On every platform, the same-run cross-check below verifies the unmodified legacy path and
    // bit-identical `uv`, `triangles`, `boundaries`, and `mesh_signature` against a direct
    // `triangulate_domain_legacy` call.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    const EXPECTED: &[(&str, &str, &str, &str, &str)] = &[
        (
            "example:curved-panels.json",
            "b38adb26d9fa21d0f18f6e903a05ba49c79b2df102cdb7a8203b62181d5a32d4",
            "74382b251e3c64218803c5bcc0c66f4199009cb3bc0cbd85334b7e5984dc1e77",
            "184e2dc9b205920963f68e4b2b8baf79ee41ec2a56e2ba8cc9020bbc0b60062d",
            "575a708ab4b2d77a",
        ),
        (
            "example:dress.json",
            "fddd5346e9989e74f9b71339febc0e847da8b603b0d4eae5f55fca59e7986ec0",
            "e791a0d0f29e088d1ea88b126b9d9fef11764fb0cae2a04f3ec51505963e5ad9",
            "e84a3cc76f6f458094870b3775636539624f6f16658dd7f77a46084102aa13d4",
            "d3d3c1b5d90d4304",
        ),
        (
            "example:local-ease.json",
            "80fa872910d967c8490df3ce2ce68a9d20d2be7ea03683eae86c72d503a2bd19",
            "c3fca86e7442d398ed62c4af2c36689c9b2d507cf1b5c5d205a61a17e241de8a",
            "06e6809a1dc3f7bd142752043c1e6e8951379144d344f7239fcb35f70b52eb18",
            "bfb40d1d8128a059",
        ),
        (
            "example:partial-chain.json",
            "b38adb26d9fa21d0f18f6e903a05ba49c79b2df102cdb7a8203b62181d5a32d4",
            "74382b251e3c64218803c5bcc0c66f4199009cb3bc0cbd85334b7e5984dc1e77",
            "184e2dc9b205920963f68e4b2b8baf79ee41ec2a56e2ba8cc9020bbc0b60062d",
            "4bdc9ed1fba56f9b",
        ),
        (
            "example:tshirt.json",
            "cb260bfcb83b44a87902421700bad37bead0a72f26d35c5bcca2418429224e73",
            "e6b00e0c2b609ef52f1c58bdc3bd485a353c00c1e36523c0c021a4216fbdaf8b",
            "91fe263dcbe57c33e1a67616ed0d7b096ff30b56fe1dd8a75f9e4134419b8cad",
            "937ce370f88f61b2",
        ),
        (
            "example:two-panel.json",
            "80fa872910d967c8490df3ce2ce68a9d20d2be7ea03683eae86c72d503a2bd19",
            "c3fca86e7442d398ed62c4af2c36689c9b2d507cf1b5c5d205a61a17e241de8a",
            "06e6809a1dc3f7bd142752043c1e6e8951379144d344f7239fcb35f70b52eb18",
            "a042d28b9906dcbc",
        ),
        (
            "rewrite:chain.json",
            "c9eab3f0fc1935a5c98cbf06a831b15e459c281bdeb4385560e97e17f99251a8",
            "08ff27e83ca31ff79886be85e20619fbbf61fee584f5b2058f835105ccdd5be3",
            "a06bf601e209c3b99bdd83def093217256a0049dc8ecd5ac6caa360285d693dc",
            "4cde9d8f3589ebb8",
        ),
        (
            "rewrite:curved.json",
            "a66f36f787be4e6d3527a3284ce57f5e3c208eaba1d1b13d3dda7e102d043d12",
            "3e201d27af1d64ae518634b7983b1cf7d78d3b8d91861cabe4254c2df6cec394",
            "76aa77dae493835e13bbdbb455494f3cef35928fa5f0ce96a7af585a17396aee",
            "cf466f0110bff7e6",
        ),
        (
            "rewrite:hole.json",
            "0aa453433aaee989c11fa525892c9d1f3f83aacb041b37ea8e2fecd915cd6b5f",
            "db7b968efade21e00edcb65e96a7220e71b799461ed4512bd83e360134aaf568",
            "09813bb277a8156061fd173a5250144b6c33ab21b7019f182376c368160ac483",
            "3d09f730a120ad1a",
        ),
        (
            "rewrite:internal-strip.json",
            "eaf06329e8236a4c0bd74b338eda722cc12941c0973be8503f0bcf5a6a479a41",
            "89228a288cf4b39f16a8d989eb2f79117df374b088bf23370b12d6b9385e9b7b",
            "45e9bbdc218118607dbcb968b446dd38c06669ebfb5c6d1bf23cea02cda2d65c",
            "0416ba9e61026ebe",
        ),
        (
            "rewrite:legacy-rectangle.json",
            "62de794b7512eb818a7cf649b17c4299097a54576850e61d6a91b3ec061621d1",
            "45288167914a86071dacd19feaba2bf5cd5db87f692f058b7f66ae585caa347d",
            "9aed34b251dbe1b3449335f34b0f71c35528a8a9984c8e67cb524f22152e09b9",
            "e390042979d1ae46",
        ),
        (
            "rewrite:local-easing.json",
            "b3761133472e5d0a0fbba5497c546fb41c79ab6c3c473f8d0f45aa278ffa635e",
            "62bbfa8b654effa0edeaf49a26ace878e9a9df34f3aa6ca7079962003879853e",
            "e0ceee8b4a924680f7e14353f541bda9102989bf3b11a54e52578cef2d3d756a",
            "d502c7072ef92c3a",
        ),
        (
            "rewrite:partial-reversed.json",
            "b3761133472e5d0a0fbba5497c546fb41c79ab6c3c473f8d0f45aa278ffa635e",
            "62bbfa8b654effa0edeaf49a26ace878e9a9df34f3aa6ca7079962003879853e",
            "b1a65807d3ff27eeab5f3a61a753f7e6941560f141b2bb8405e28a8406167a35",
            "1aa479ca229c0784",
        ),
        (
            "preset:basic-tshirt-1",
            "e266d31e550d1d405e066b2a5c303ea2150fa2ecedd9b980b1cc41a22e98f6ea",
            "9ceea19723d1ef97e4a4ebfe5fb323ff985aa72fe075f6588d9819aae92cb715",
            "41d2dfa9d91b2ce63a18b2624da53e3c84a3e988c4b2255894aa6f8d307eb2c5",
            "024e2099da9f3dcd",
        ),
        (
            "preset:basic-dress-1",
            "60fefcd58afb8bc7ab21e7cbd938c7adfef3f7c63ff533f0045d85caef8f541b",
            "908038a80eecd2fa755086dfc5f6421aa93beab4f9699352be995626ed02453c",
            "0036bda2a59c004f0d471f13de6ab7ee77c2773a919fbe8f51c33b23feb91399",
            "bc96b7923b2088a6",
        ),
        (
            "spec:dress-default",
            "2728329c7aed0c27b40e9ff1fa0fd907dcde67dfcd041ac899bd3fce2ace7e52",
            "7692f5e5ca16da8136fb0e3edfaacac520e6c50777a64407a0a50854e7e11564",
            "2623ed03371402cd22428395ce493cd306db6d35fb3fbc885491795bf821a671",
            "158787a9788e44a8",
        ),
        (
            "spec:sheath-square-midi",
            "2c78bd4bee5cce070d262c4ab19a785b123de3a05e66660952f0f995e6eb3001",
            "7a074c846e35cd4cc3b57d4a64cd3d4383f7cb2a280c0c2aa2ae340eaacb34d7",
            "aec9dee3696d23a03c42ec12a189c6d6ef04c1f332a4b468ef4e2819ea5ae74e",
            "d915d185f523d55e",
        ),
        (
            "spec:slip-v-midi",
            "13e49ce6797a0c3a69f789fb91d7656ab9b0109c766ec1dfb9f8ff4c5256d73e",
            "cb2db55c1ccd0431ab8be9a70057c88c4dcc3280208713ff8a86406d767b1ccb",
            "8587ba57f9a55fa908c35f812a8668d43965b750bbb745c8dab850555444fe90",
            "d69576a58b8c6442",
        ),
        (
            "spec:cowl-slip-knee",
            "16f0654f5b9a409b6aa78802e8ed2756e856022668c76dc4b381eb92f1720178",
            "1916c54de0a24b8641b51a6908b3af0678488b2c667545122611ed99300e6b06",
            "cbfbbd287fe30158a4ddb94feab1b2158bb74a50e7f826a88602ccaf78a1b0cd",
            "a08b26a4f4bffb00",
        ),
        (
            "spec:strapless-sweetheart-flare",
            "9605e37fd3966399cbd39154e1a7416db39500d6472d26b58cb8e1b4240e2247",
            "574ac04cffe4f19e3e9323456e7fad20bba577397851bfd1457d953014b8fe9a",
            "7daf381e23354cd2528e6428a0d0d35e2b6f881c1cfbfefc089d1bebd1452ec8",
            "d17bb268d25ff6f7",
        ),
        (
            "spec:halter-v-ankle",
            "5c3c1d8a1540c2af89a877c29d01f0a1c0089f95dcaebe5a9e7c04da44897c7c",
            "97ecf0013fe4e333a3db1872270cca81408f933f442a3d1c3d722303ac8921bc",
            "c0933599af0679cea159371d578f7e4fca7bd179eb15531e35063ffce5dca3f5",
            "c6c4c961a98bab14",
        ),
        (
            "spec:boat-shift",
            "14f96d7070e70c4039da825f3b88cd21e2e70ca3a2c907f87da114f424117db6",
            "6cc18489b5e1170fea37f90abad3440ebd966e4dfdd039d025b55d9eea1b681e",
            "43f348fe675cc0bddfbe80705b87b7e38bc6c6432d01f6f3a00998343917ab72",
            "a3f0c21c4fc5b455",
        ),
        (
            "spec:short-sleeve-a-line",
            "916fdc0fe076f0916bd87380b7814de7c99510d8cdc6df8bfe24b79c74206a53",
            "361a7637f5e9a2652f506f024bca5fe6e1c7fa10a935050ef22362db35d7b8cc",
            "96354ede3839ef47a55cdd78fe60506cffb578f0dfb7fa83c951565f72f35b1b",
            "0464e76fb6fa4190",
        ),
        (
            "spec:long-sleeve-flare-ankle",
            "2e1310c7c5e7b53a19d1ae2f02d84d0bd626d2ffb55b5b81a64e87fc49c9f297",
            "950591d2184331f4b787cf8874a9bd6d21f7083d3557b531f41a9535c0760721",
            "81f507030c833cef09a30688eb6cffb31c7abc7b375bfd6ed7a091ff9d22e387",
            "1ad1915ad53abae6",
        ),
        (
            "spec:tiered-sundress",
            "af1e1d51ce2114c01d72c9080f425cda32c5a0428bead1d63cbd7b0412b52013",
            "c4bc48493feaff22494a7e88c52be530fa3b0044222714a157204121c05a862c",
            "af9966e1d9a4bd0ee54d4c6f2050bcaac5668978f38a168dc6cc7ea9c6dafb02",
            "20c43c3496132af1",
        ),
        (
            "spec:ruffle-hem-scoop",
            "dc5500aeac799e1e13ac5cdc23d1ac1d48a2f0838cea9ebd8fdabc298c922b10",
            "b12b3384feca183a91e658a00fc5a9d0da32a262a104d4a335204b25bd314ad4",
            "b30170ca4eb747d8a72613bc7b9f8df5f73d665a2f5f57bc23825ae2e9826cb2",
            "29d2a26e602300c3",
        ),
        (
            "spec:high-low-v",
            "4a9312ea2cdd4e3cb0a0ea15f615690f08820e143568aa8168ba86edfee7f44e",
            "6a9db06d6bdabb63fed68a60095185b820f7d3637d6f363b866b7fdb5ac458bd",
            "fdb35a92f7dbe90cd1b91447dd72257a4a8eaedeb10dbd1a76763403948fc817",
            "b8a7e993ac166598",
        ),
        (
            "spec:dirndl-sweetheart",
            "18bc549c997c862e6e06884087088f41696ad39926ecab0d0c73f74cc4ec6f7f",
            "f0d096eb1f2348e404224e60577e1b069516630f2b029d9ade3e42d965a83b4e",
            "28390d655300dd36d83c070de60379271666c3c325a496d93aa4499c1755765b",
            "fa6848b420f844cb",
        ),
        (
            "spec:wrap-dress",
            "bdb5a84181c457ce32f2c98f740835b7d41ea912f56a039e0b84c9a73b16642b",
            "4776f2a1001dd549ef564972f07cc61f322be4f5ad332910e96fb5b878e5b20e",
            "95d59924e966c4b2fabd46e42724fa76edf804aa6e21f4d6621ad34d2c6deb77",
            "55a552fbe595e9dc",
        ),
        (
            "spec:side-slit-gown",
            "92a6c5c1ea33a13824751da313fc2dcdd8820535d83e89f3090d65d045878ffa",
            "7ef7651097fd1dc3c9f1f17989282bca9ee1ac31b7296aa755c39619ee172d9b",
            "08cbc12644db5097b4bec1e048bd558860ee73443358ff95fc3d9c2b2d4520f1",
            "91ad2ceedb4460ed",
        ),
        (
            "spec:red-gown",
            "2fd61e23eb0707914efb94ccd4192ff275994699ebc3e64271920d29c681f50d",
            "401582d3bb7d45cb2802e1e7e0ee47c7188ea7f4213319a20ce7a4ed860183ba",
            "37c0c653df6c3cf528b89c70f788c9f804ab5c2ac4af49f02929adc1b1285375",
            "7681a387eda1b3bc",
        ),
        (
            "spec:top-cami",
            "89d4764faf1275d17c8e43e3ccc82a2e30361339fa1c995d5e400a58109d4fc5",
            "ebd715f897a674d5ff48e46ccd57ec2e4d865aa3633903fa098b81af322c00a9",
            "7c24883589ce861839e72177734baa470c404d7d194183ece2c6f040783b8449",
            "0d7faf886c660edc",
        ),
        (
            "spec:top-crop-ruched-bandeau",
            "1bc01e093c34c4076e5c07bde76a77a8b04a0ae3a8926461e1bd4634cc34d08a",
            "8b86ee0214e7092ba4ee3b2664281a25f45fff395ec234e98047db7cfa7fb666",
            "c7accd8e83982f15272d290494cb80d2b46d7863ca90d72136e9a46afa84b7c9",
            "cc2b5c221a325fdd",
        ),
        (
            "spec:top-tee",
            "59339cdecbc20f6d2bbc124a2ca196e387f0c7fb781faa0f88a4e6bfcaaf585f",
            "8dd7f260378c0bfb34bfeab7857de996d09609473b1a22d815e1d016c6492aca",
            "62448e1c39a8516394e4479c7477f7f53471b557487d4565d988ccc5b9c381d8",
            "ca3de849e7c10c09",
        ),
        (
            "spec:skirt-pencil-back-slit",
            "c0a95676e08755d21e32a1839b1f6871dde0150629548ed05b9b228a60a3b8d8",
            "f68f94cbc16e1436bc3cfedb982c48475f8ebf9156e860afd4392f6617c16a44",
            "ad08e4d4081c710e033273f2dd64963631af91e189f27703efc0832efb096c60",
            "fcbfd02cb2097ad2",
        ),
        (
            "spec:skirt-a-line-midi",
            "9a24852f7673560ea484fcf9e793dcce4e984b55336993a079260ce184bc3bab",
            "502fc314c5972f5f60b96a6c03bd87ec79521a929d0757fdcf2a789c3e351bb1",
            "e756488541877fee86e226afe17ec7776fc414e1e808962702fa77b5e649491e",
            "9765ac74c5f8139b",
        ),
        (
            "spec:skirt-tiered-ankle",
            "a7740a71fcf6f97477b002c74311d348eda513d06463b8c29913720e6a22b269",
            "f8122e5cff18d58a2e9089e0b86dd0ec4ab1f781c25756fbdde607b5e3ea2816",
            "468f909470bd622373134a596045f013b7fb9985ff8bcf21403fb6f277a41a19",
            "67a43e1fdc2ad995",
        ),
        (
            "spec:skirt-gathered-mini",
            "fa3774b4883089afc70be59659bfa02eb332abe7164b5b93577c85963dbe172f",
            "a99678f099eb2ea6947e389daa610119ab4bf608bd5cf665594617de4bb14e23",
            "102ab52933f34880e7ea494f10e905c77e96ae02b113a087772d794f88b34c33",
            "b2cdd9050cdf3ebe",
        ),
        (
            "spec:bomber-cropped-leather",
            "569b002a2f93f9f9ffa120cceba4ed21cd0c74d153274209684c213298c2e74a",
            "c8ef432b24ec61b2fe79a823ecb09c27259ab49714da8c484edfd1532d403e04",
            "aa5262809798c313d7a75ac596b3852dfd5b7318cea97642ec1a6df55147a280",
            "651dafb9ac5180d5",
        ),
        (
            "spec:hoodie-raglan",
            "dc8d0ab7dd4c21acf47eae97149e48b34456a2ddbb6e4eb3d249c70aad09882c",
            "f5528f86efdef1b39ee3ff2055a78f4142604429179059a2b49e04e582398d35",
            "f2ba3123b2faf59d371f6e39dbcaa573426f6d02fc2a73efdb373312da6e1f42",
            "61be3d8460c9d243",
        ),
        (
            "spec:trousers-cargo",
            "0f547097bc5c6030c5015aeab5b447a8c0e80841cfc7cd3a9cc8089080314598",
            "1f3081d7b08e1e16cc112f30c299f3474866d2bf1a33a1724911dcff61dc60a2",
            "29c51058c706abe5dbab7573aa0d5ef9e92d33f43ae6aae8d0e58d7e21013b9e",
            "9afa9c86201ab8bb",
        ),
        (
            "spec:jumpsuit-zip",
            "0e540640fc6ba8c86d2aa26262a88c7bd3b9995bb55ab4489741d1ebd26d152d",
            "79e1b70fb4e0eab6224fb930259bc4c4443ce0aa527c7947896eaeebbd2c2ce0",
            "352872ecf89b3d5489996d8fe07c618a9ea2331db80fd12511dd82eabe56586e",
            "3d6cb4e5756a63b4",
        ),
        (
            "spec:cape-stand",
            "7d86dcae0478c24e1cbf974e53d77f540505b755609a481d4fc3bcd3e5073665",
            "9050ec41c5d18047d389f5cfaaeb2e49504fb3a6c9e01342c2ff4e091796c252",
            "ea64e25bf425ad0ee166bccb82d6176eabf8d565a66ccbe6eaa0a957b41f8b61",
            "425e7677b1d036eb",
        ),
        (
            "spec:leotard-colorblock",
            "ecfddca755793d62310632f1d0d3199a76f66b94861f50529704db4b841bd420",
            "a477a4dbaf3bd7884687a262c390f94cd08efc31384138764067b156f1366f0a",
            "665bb21b74913debc7b8cfcdc89eb9244e2fb847fc06d186765f4bf933f05b9c",
            "2a69746ad7735e4d",
        ),
        (
            "spec:boxer-briefs-pouch",
            "520a4704eae73123900025b8b394a99ebcdd0b9b9f9c12ba1e8fa983ba82cae7",
            "c6d22a47d2b4635ccfe59e89db6b24877d33928f4a7218974602e310e8449a73",
            "5cd60c15ec9f94f7f04a9c0794fdc3d0ab13a8ca36c2bb2edf5c95fe28aa632d",
            "1567a49b845f12a0",
        ),
        (
            "spec:bikini-set",
            "f95dac1148c86aba69f70afbaf3645b5918ae0a7414cdb3de7dbd782f5aaaeab",
            "173d54b50517a5bd9257adf2e1acbae90700f06e6086a4d0691166ad7249beec",
            "40fcd4ee380bc603b24a2d6d6aabb7c7e20263b79f87bfbba5fcd974212ff340",
            "4ba0315dca40237a",
        ),
        (
            "spec:polo-default",
            "d5edb355a88e6de08782ddef879a49c0f7260ef320fcce352b1b5eaba3edee19",
            "716ab5e0353b89fea67fe054e2bed24ee50a9d5cf16d10d370302966167c8976",
            "56e766ff75f8126aa14da96c621ae7481a4c0201aef21cff81645c91cc61964b",
            "088968733ad090ba",
        ),
        (
            "spec:trench-default",
            "e1718d2485924198c59adea08606a8dbb80e1bacca626c3cccfba72f2f2fc8f3",
            "b7c2d7cc4731ea25f51e57b8fc6f108b1def517ebea0991259aadb9541703c5e",
            "7d8913aaf26f18414c7b65ce4daa9bca20337888c971ecc9c63664b9abc2d8b8",
            "9f693572c3968c35",
        ),
        (
            "spec:blazer-default",
            "7d4eea5653dbc82afe0c301d9eddc52075115b7ca2c5325fd5fc50a86060a8d3",
            "ec18d4c76bc06c6cb9b11d1d6d36907b45744a64214024f7b7b7a2d88fc2426d",
            "aeec3f78a177cbc39421207edd44d13fe647ae0655d2ae9dc9b79fc778abf6bc",
            "f3bb6c2a528f4db2",
        ),
        (
            "near-miss:8um-1.5deg",
            "5146724fe0c70a72cf09465ff65342b1abe4cd62ec995d75838181355fef5cdc",
            "6ed8b5bdcf93131907758006446206a535b1825a8456a764f5c6482f22cfecc7",
            "b32b4f2390e7674cd2926de7eb76fedb1b1b42d3e965c997aa5f0175d5f67bb9",
            "698a597d03b00726",
        ),
        (
            "near-miss:0.4um-0.5deg",
            "ce12da6b64816bffea5a181e66b559c3892b63ef9be15f27d2c46dba89e6ab04",
            "9c7ce79adc67ba7e85326a6e26a721245c45a823c1d4a1c7e0949813ce21eaac",
            "e640cd5436728c1a0abbbba2d0c396f881795497eb47d0741f4457b4ccc4eea1",
            "43e1389bb5b75b5c",
        ),
        (
            "near-miss:8um-90deg",
            "ad0c8336ade24e10cc18f9de76044f3fe98576f53939cc130675773c6ed8e411",
            "814fddd7231b1378e3718af9c7fbe9bc3b5d7b82cdf056777e1c6f2d99b2fc1e",
            "2e86a0b57d70121b60e711646c376fee37381dd4f5079e328f70f26dc657f18e",
            "b9ac8581dd45a9f6",
        ),
        (
            "synthetic:micro-v-notch",
            "2aa84778ad0d254e37c1dca6053225a571123490638dd6e5a07fa327a19a152c",
            "d64363c80d1a0ae808ecf2bda3d5be4cbf72f29e1b89d241f5fb6a68580c0338",
            "dfafdb766a5adea1e4be617feaab0afaa8c614527e782780b8cb7a0753529058",
            "8d6b3dc2f084b9db",
        ),
    ];

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let default_mat = Material::default();
    let mut actual: Vec<(String, String, String, String, String)> = Vec::new();

    let mut check_fixture = |label: String, template: &GarmentTemplate, expect_fallback: bool| {
        let compiled = template.compile().unwrap();
        let mut legacy_compiled = compiled.clone();
        let mut saw_fallback = false;

        for (panel, range) in template.panels.iter().zip(&compiled.panels) {
            let Some(poly) = &panel.polygon else {
                continue;
            };
            let kind = poly.domain_validation_kind().unwrap_or_else(|e| {
                panic!("{label} ({}): domain_validation_kind failed: {e}", panel.id)
            });
            if expect_fallback {
                assert_eq!(
                    kind, "legacy_disjoint_with_fallback",
                    "{label} ({}): expected LegacyDisjointWithFallback path, got {kind}",
                    panel.id
                );
                saw_fallback = true;
            } else {
                assert!(
                    matches!(kind, "boundary_only" | "legacy_disjoint"),
                    "{label} ({}): historical fixture must take unmodified legacy fast path, got {kind}",
                    panel.id
                );
            }

            let actual_built = poly.build(&default_mat).unwrap();
            let legacy_built = poly.build_legacy_direct(&default_mat).unwrap();
            assert!(
                actual_built.junction_vertices.is_empty(),
                "{label} ({}): legacy path must emit no junction vertices",
                panel.id
            );
            assert_eq!(
                actual_built.mesh.uv.len(),
                legacy_built.mesh.uv.len(),
                "{label} ({}): uv count mismatch vs direct legacy",
                panel.id
            );
            for (a, b) in actual_built.mesh.uv.iter().zip(&legacy_built.mesh.uv) {
                assert_eq!(
                    a.x.to_bits(),
                    b.x.to_bits(),
                    "{label} ({}): uv.x bits mismatch vs direct legacy",
                    panel.id
                );
                assert_eq!(
                    a.y.to_bits(),
                    b.y.to_bits(),
                    "{label} ({}): uv.y bits mismatch vs direct legacy",
                    panel.id
                );
            }
            let actual_tris: Vec<[usize; 3]> = actual_built
                .mesh
                .triangles
                .iter()
                .map(|t| t.vertices)
                .collect();
            let legacy_tris: Vec<[usize; 3]> = legacy_built
                .mesh
                .triangles
                .iter()
                .map(|t| t.vertices)
                .collect();
            assert_eq!(
                actual_tris, legacy_tris,
                "{label} ({}): triangles mismatch vs direct legacy",
                panel.id
            );
            assert_eq!(
                actual_built.boundaries, legacy_built.boundaries,
                "{label} ({}): boundaries mismatch vs direct legacy",
                panel.id
            );

            // Rebuild `legacy_compiled` panel geometry from the direct legacy call so
            // `fixture_hashes` (including `mesh_signature`) cross-checks end-to-end.
            let v0 = range.vertices.start;
            assert_eq!(range.vertices.len(), legacy_built.mesh.uv.len());
            for (k, &uv_legacy) in legacy_built.mesh.uv.iter().enumerate() {
                legacy_compiled.mesh.uv[v0 + k] = uv_legacy;
            }
            assert_eq!(range.triangles.len(), legacy_built.mesh.triangles.len());
            for (k, t_legacy) in legacy_built.mesh.triangles.iter().enumerate() {
                legacy_compiled.mesh.triangles[range.triangles.start + k].vertices =
                    t_legacy.vertices.map(|i| v0 + i);
            }
            let legacy_panel_boundaries: BTreeMap<String, Vec<usize>> = legacy_built
                .boundaries
                .iter()
                .map(|(bname, chain)| (bname.clone(), chain.iter().map(|&i| v0 + i).collect()))
                .collect();
            let panel_idx = compiled
                .panels
                .iter()
                .position(|p| p.id == range.id)
                .unwrap();
            legacy_compiled.panels[panel_idx].boundaries = legacy_panel_boundaries;
        }
        if expect_fallback {
            assert!(
                saw_fallback,
                "{label}: expected at least one LegacyDisjointWithFallback polygon panel"
            );
        }

        let actual_h = fixture_hashes(template, &compiled);
        let legacy_h = fixture_hashes(template, &legacy_compiled);
        assert_eq!(
            actual_h.0, legacy_h.0,
            "{label}: mesh.uv bits drifted from direct legacy triangulation"
        );
        assert_eq!(
            actual_h.1, legacy_h.1,
            "{label}: mesh.triangles drifted from direct legacy triangulation"
        );
        assert_eq!(
            actual_h.2, legacy_h.2,
            "{label}: panel boundaries drifted from direct legacy triangulation"
        );
        assert_eq!(
            actual_h.3, legacy_h.3,
            "{label}: mesh_signature drifted from direct legacy triangulation"
        );
        actual.push((label, actual_h.0, actual_h.1, actual_h.2, actual_h.3));
    };

    for path in sorted_json_files(&root.join("examples/templates")) {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let text = std::fs::read_to_string(&path).unwrap();
        let template: GarmentTemplate = serde_json::from_str(&text).unwrap();
        check_fixture(format!("example:{name}"), &template, false);
    }

    for path in sorted_json_files(&root.join("tests/fixtures/rewrite")) {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if name == "manifest.json" || name.starts_with("invalid-") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let template: GarmentTemplate = serde_json::from_str(&text).unwrap();
        check_fixture(format!("rewrite:{name}"), &template, false);
    }

    for (label, template) in [
        (
            "preset:basic-tshirt-1",
            presets::basic(GarmentKind::Tshirt, 1),
        ),
        (
            "preset:basic-dress-1",
            presets::basic(GarmentKind::Dress, 1),
        ),
    ] {
        check_fixture(label.to_string(), &template, false);
    }

    let body = Body::of_avatar(&root.join("assets/makehuman/mannequin.obj")).unwrap();
    let bench_text = std::fs::read_to_string(root.join("evals/garment-specs/bench.json")).unwrap();
    let bench_val: serde_json::Value = serde_json::from_str(&bench_text).unwrap();
    let mut specs: Vec<(String, GarmentSpec)> = bench_val["specs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["id"].as_str().unwrap().to_owned(),
                serde_json::from_value(c["spec"].clone()).unwrap(),
            )
        })
        .collect();
    specs.push((
        "polo-default".to_string(),
        serde_json::from_value(serde_json::json!({"kind": "polo"})).unwrap(),
    ));
    specs.push((
        "trench-default".to_string(),
        serde_json::from_value(serde_json::json!({"kind": "trench"})).unwrap(),
    ));
    specs.push((
        "blazer-default".to_string(),
        serde_json::from_value(serde_json::json!({"kind": "blazer"})).unwrap(),
    ));

    for (id, spec) in specs {
        let built = garment_spec::compile(&spec, &body, None).unwrap();
        check_fixture(format!("spec:{id}"), &built.template, false);
    }

    // LegacyDisjointWithFallback fixtures (`<= 10 µm` disjoint near-misses that compiled cleanly
    // on base `71da698` must keep compiling bit-identically via the unmodified legacy path).
    let near_settings = MeshingSettings {
        target_edge_m: 0.05,
        ..Default::default()
    };
    let mut near_8um_15deg = rect_poly(0.5, 0.5, near_settings.clone());
    near_8um_15deg
        .lines
        .push(line("l1", &[(0.10, 0.25), (0.40, 0.25)], false));
    let rad15 = 1.5_f64.to_radians();
    let s1 = DVec2::new(0.20, 0.25 + 8e-6);
    let e1 = s1 + DVec2::new(rad15.cos(), rad15.sin()) * 0.15;
    near_8um_15deg
        .lines
        .push(line("l2", &[(s1.x, s1.y), (e1.x, e1.y)], false));

    let mut near_04um_05deg = rect_poly(0.5, 0.5, near_settings.clone());
    near_04um_05deg
        .lines
        .push(line("base_line", &[(0.10, 0.25), (0.40, 0.25)], false));
    let rad05 = 0.5_f64.to_radians();
    let s2 = DVec2::new(0.20, 0.25 + 4e-7);
    let e2 = s2 + DVec2::new(rad05.cos(), rad05.sin()) * 0.15;
    near_04um_05deg
        .lines
        .push(line("near_acute", &[(s2.x, s2.y), (e2.x, e2.y)], false));

    let mut near_8um_90deg = rect_poly(0.5, 0.5, near_settings);
    near_8um_90deg
        .lines
        .push(line("l1", &[(0.10, 0.25), (0.40, 0.25)], false));
    near_8um_90deg
        .lines
        .push(line("l2", &[(0.25, 0.25 + 8e-6), (0.25, 0.40)], false));

    // Confirm `0.4 µm @ 0.5°` compiles bit-identically to 71da698 (owner rule: what opens today
    // keeps opening even when OGC refuses it) while draping still gives the same OGC error.
    {
        let built_04 = near_04um_05deg.build(&default_mat).unwrap();
        let x: Vec<DVec3> = built_04.mesh.uv.iter().map(|p| p.extend(0.0)).collect();
        let tris: Vec<[usize; 3]> = built_04.mesh.triangles.iter().map(|t| t.vertices).collect();
        let ogc_err = OgcWorld::new(&x, tris, x.len(), std::iter::empty::<[usize; 2]>())
            .expect_err("0.4 µm @ 0.5° legacy mesh must fail OGC initial-face check");
        assert!(
            ogc_err.contains("OGC degenerate initial face"),
            "unexpected OGC error for 0.4 µm @ 0.5° legacy mesh: {ogc_err}"
        );
    }

    for (label, poly) in [
        ("near-miss:8um-1.5deg", near_8um_15deg),
        ("near-miss:0.4um-0.5deg", near_04um_05deg),
        ("near-miss:8um-90deg", near_8um_90deg),
    ] {
        let template = single_panel_template(poly, 0.2);
        check_fixture(label.to_string(), &template, true);
    }

    // Synthetic 1.1 µm-leg 48.45° V-notch fixture (kept inside this single Linux-gated EXPECTED
    // table rather than scattering per-platform hashes across other tests).
    let micro_v_notch = PolygonPattern {
        points: vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.3, 0.0),
            DVec2::new(0.3, 0.3),
            DVec2::new(0.15000045, 0.3),
            DVec2::new(0.15, 0.2999990),
            DVec2::new(0.14999955, 0.3),
            DVec2::new(0.0, 0.3),
        ],
        edges: vec![
            "bottom".into(),
            "right".into(),
            "top_r".into(),
            "notch_r".into(),
            "notch_l".into(),
            "top_l".into(),
            "left".into(),
        ],
        subdivisions: 0,
        meshing: Some(MeshingSettings::default()),
        curves: BTreeMap::new(),
        holes: vec![],
        lines: vec![],
        target_lengths: BTreeMap::new(),
        seam_allowances: BTreeMap::new(),
        notches: BTreeMap::new(),
        corner_treatments: BTreeMap::new(),
    };
    check_fixture(
        "synthetic:micro-v-notch".to_string(),
        &single_panel_template(micro_v_notch, 0.2),
        false,
    );

    assert_eq!(
        actual.len(),
        53,
        "expected 49 historical + 3 LegacyDisjointWithFallback near-miss + 1 micro-v-notch fixtures"
    );

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        assert_eq!(
            actual.len(),
            EXPECTED.len(),
            "fixture count mismatch against base 71da698"
        );
        for ((name, uv, tri, bnd, sig), &(e_name, e_uv, e_tri, e_bnd, e_sig)) in
            actual.iter().zip(EXPECTED.iter())
        {
            assert_eq!(name, e_name, "fixture order mismatch");
            assert_eq!(uv, e_uv, "{name}: mesh.uv bits drifted from base 71da698");
            assert_eq!(
                tri, e_tri,
                "{name}: mesh.triangles drifted from base 71da698"
            );
            assert_eq!(
                bnd, e_bnd,
                "{name}: panel boundaries drifted from base 71da698"
            );
            assert_eq!(
                sig, e_sig,
                "{name}: mesh_signature drifted from base 71da698"
            );
        }
    }
}

#[test]
fn crossing_lines_produce_valid_manifold_mesh_with_exact_intersections() {
    let mat = Material::default();
    let settings = MeshingSettings {
        target_edge_m: 0.05,
        ..Default::default()
    };

    // Panel with curved top edge, a clockwise hole, X-crossing, triple crossing,
    // straight & curved outline T-junctions, hole-rim touch, 10 µm snap-bend near a 3rd
    // segment 6 µm away, 3-line acute 5° wedge, and two curved lines crossing at 15°.
    let mut poly = rect_poly(1.0, 0.8, settings.clone());
    poly.curves.insert(
        "top".into(),
        [DVec2::new(0.70, 0.88), DVec2::new(0.30, 0.88)],
    );
    poly.holes.push(cw_hole("h", 0.72, 0.12, 0.88, 0.28));

    // X-crossing at (0.20, 0.20) + straight outline T-junctions on bottom/left.
    poly.lines
        .push(line("x_h", &[(0.0, 0.20), (0.35, 0.20)], false));
    poly.lines
        .push(line("x_v", &[(0.20, 0.0), (0.20, 0.35)], false));

    // Triple crossing at (0.50, 0.30) + hole-rim touch at (0.72, 0.20).
    poly.lines
        .push(line("tri_a", &[(0.40, 0.30), (0.60, 0.30)], false));
    poly.lines
        .push(line("tri_b", &[(0.50, 0.20), (0.50, 0.40)], false));
    poly.lines
        .push(line("tri_c", &[(0.42, 0.22), (0.58, 0.38)], false));
    poly.lines
        .push(line("hole_touch", &[(0.62, 0.20), (0.72, 0.20)], false));

    // Curved top-edge T-junction at top curve midpoint t = 0.5.
    let top_mid = curves::cubic(
        [
            DVec2::new(1.0, 0.8),
            DVec2::new(0.70, 0.88),
            DVec2::new(0.30, 0.88),
            DVec2::new(0.0, 0.8),
        ],
        0.5,
    );
    poly.lines.push(line(
        "curved_t",
        &[(top_mid.x, 0.55), (top_mid.x, top_mid.y)],
        false,
    ));

    // 10 µm-cluster snap-bend with a third segment 6 µm away from the bent segment.
    poly.lines
        .push(line("snap_target", &[(0.05, 0.50), (0.25, 0.50)], false));
    poly.lines.push(line(
        "snap_arm",
        &[(0.15, 0.50 + 8e-6), (0.15, 0.65)],
        false,
    ));
    poly.lines.push(line(
        "near_third",
        &[(0.15 + 6e-6, 0.58), (0.28, 0.58)],
        false,
    ));

    // 3-line acute 5° crossing wedge (no collapse).
    let apex = DVec2::new(0.65, 0.55);
    let ang5 = 5.0_f64.to_radians();
    poly.lines.push(line(
        "wedge_1",
        &[(apex.x - 0.05, apex.y), (apex.x + 0.15, apex.y)],
        false,
    ));
    poly.lines.push(line(
        "wedge_2",
        &[
            (apex.x, apex.y),
            (apex.x + 0.15 * ang5.cos(), apex.y + 0.15 * ang5.sin()),
        ],
        false,
    ));
    poly.lines.push(line(
        "wedge_3",
        &[
            (apex.x + 0.04, apex.y - 0.04),
            (apex.x - 0.04, apex.y + 0.04),
        ],
        false,
    ));

    // Two curved lines crossing at ~15° (no curve zipping).
    let ang15 = 15.0_f64.to_radians();
    let c0 = DVec2::new(0.35, 0.65);
    let c_len = 0.08;
    poly.lines.push(InternalLine {
        id: "curve_x1".into(),
        points: vec![c0 - DVec2::new(c_len, 0.0), c0 + DVec2::new(c_len, 0.0)],
        tangents: vec![DVec2::new(0.025, 0.004), DVec2::new(0.025, -0.004)],
        closed: false,
        group: None,
    });
    let dir15 = DVec2::new(ang15.cos(), ang15.sin());
    let perp15 = DVec2::new(-dir15.y, dir15.x);
    poly.lines.push(InternalLine {
        id: "curve_x2".into(),
        points: vec![c0 - dir15 * c_len, c0 + dir15 * c_len],
        tangents: vec![
            dir15 * 0.025 + perp15 * 0.004,
            dir15 * 0.025 - perp15 * 0.004,
        ],
        closed: false,
        group: None,
    });

    let expected_outer = poly.outer_points().unwrap();
    let expected_hole = poly.holes[0].points.clone();

    let built1 = poly
        .build(&mat)
        .expect("arrangement build 1 should succeed");
    let built2 = poly
        .build(&mat)
        .expect("arrangement build 2 should succeed");

    // Determinism: bit-identical UVs, triangles, boundaries, junction_vertices across runs.
    assert_eq!(built1.mesh.uv.len(), built2.mesh.uv.len());
    for (a, b) in built1.mesh.uv.iter().zip(&built2.mesh.uv) {
        assert_eq!(a.x.to_bits(), b.x.to_bits());
        assert_eq!(a.y.to_bits(), b.y.to_bits());
    }
    assert_eq!(
        built1
            .mesh
            .triangles
            .iter()
            .map(|t| t.vertices)
            .collect::<Vec<_>>(),
        built2
            .mesh
            .triangles
            .iter()
            .map(|t| t.vertices)
            .collect::<Vec<_>>()
    );
    assert_eq!(built1.boundaries, built2.boundaries);
    assert_eq!(built1.junction_vertices, built2.junction_vertices);

    assert_manifold_and_ccw(&built1.mesh);

    // Outer and hole vertices must be bit-identical to input.
    for &p in &expected_outer {
        assert!(
            built1
                .mesh
                .uv
                .iter()
                .any(|u| u.x.to_bits() == p.x.to_bits() && u.y.to_bits() == p.y.to_bits()),
            "outer vertex {p:?} not bit-identical in mesh.uv"
        );
    }
    for &p in &expected_hole {
        assert!(
            built1
                .mesh
                .uv
                .iter()
                .any(|u| u.x.to_bits() == p.x.to_bits() && u.y.to_bits() == p.y.to_bits()),
            "hole vertex {p:?} not bit-identical in mesh.uv"
        );
    }

    // Analytical intersections appear in mesh.uv within 1e-12 m and in junction_vertices.
    for (label, pt) in [
        ("X-crossing", DVec2::new(0.20, 0.20)),
        ("T-bottom", DVec2::new(0.20, 0.0)),
        ("T-left", DVec2::new(0.0, 0.20)),
        ("triple", DVec2::new(0.50, 0.30)),
        ("hole-touch", DVec2::new(0.72, 0.20)),
        ("curved-T", top_mid),
        ("wedge-apex", apex),
    ] {
        let idx = built1
            .mesh
            .uv
            .iter()
            .position(|u| u.distance(pt) < 1e-12)
            .unwrap_or_else(|| panic!("missing exact intersection/T-junction {label} at {pt:?}"));
        assert!(
            built1.junction_vertices.contains(&idx),
            "{label} vertex {idx} must be in junction_vertices"
        );
    }

    // Ordinary outer corners (no internal line touches them) must NOT be in junction_vertices.
    for corner in [
        DVec2::new(0.0, 0.0),
        DVec2::new(1.0, 0.0),
        DVec2::new(1.0, 0.8),
        DVec2::new(0.0, 0.8),
    ] {
        let idx = built1
            .mesh
            .uv
            .iter()
            .position(|u| u.distance(corner) < 1e-12)
            .unwrap();
        assert!(
            !built1.junction_vertices.contains(&idx),
            "ordinary outer corner {corner:?} must NOT be in junction_vertices"
        );
    }

    // Every boundary and internal line chain must be connected and composed of actual mesh edges.
    let edges = mesh_edge_set(&built1.mesh);
    for (name, chain) in &built1.boundaries {
        assert_chain_connected_and_on_edges(chain, &edges, name);
    }
}

#[test]
fn crossing_mesh_preserves_angle_and_area_bounds_away_from_acute_junctions() {
    let mat = Material::default();
    let max_metric_area = 3.0_f64.sqrt() / 4.0;

    for settings in [
        MeshingSettings {
            target_edge_m: 0.04,
            anisotropy: 1.0,
            axis_degrees: 0.0,
            min_angle_degrees: 25.0,
            ..Default::default()
        },
        MeshingSettings {
            target_edge_m: 0.04,
            anisotropy: 2.0,
            axis_degrees: 37.0,
            min_angle_degrees: 25.0,
            ..Default::default()
        },
    ] {
        for angle_deg in [90.0_f64, 45.0, 15.0, 5.0] {
            let mut poly = rect_poly(0.6, 0.6, settings.clone());
            let c = DVec2::new(0.3, 0.3);
            let r = 0.2;
            let rad = angle_deg.to_radians();
            poly.lines
                .push(line("l1", &[(c.x - r, c.y), (c.x + r, c.y)], false));
            poly.lines.push(line(
                "l2",
                &[
                    (c.x - r * rad.cos(), c.y - r * rad.sin()),
                    (c.x + r * rad.cos(), c.y + r * rad.sin()),
                ],
                false,
            ));

            let built = poly.build(&mat).unwrap_or_else(|e| {
                panic!(
                    "angle {angle_deg}° aniso={} failed: {e}",
                    settings.anisotropy
                )
            });
            assert_manifold_and_ccw(&built.mesh);
            let q = meshing::quality(&built.mesh.triangles, &settings);
            assert!(
                q.max_metric_triangle_area <= max_metric_area * (1.0 + 1e-9),
                "area bound violated at {angle_deg}°: {}",
                q.max_metric_triangle_area
            );

            // Check Spade's angle contract: every triangle outside an acute junction's
            // concentric-shell protection zone (vertices not at the junction and shortest
            // metric edge not bridging the two acute legs l1/l2) satisfies min_angle_degrees.
            // When the metric crossing angle >= min_angle_degrees, EVERY triangle must pass.
            let dir1 = settings.to_metric(DVec2::new(1.0, 0.0)) - settings.to_metric(DVec2::ZERO);
            let dir2 = settings.to_metric(DVec2::new(rad.cos(), rad.sin()))
                - settings.to_metric(DVec2::ZERO);
            let metric_cross = dir1.angle_to(dir2).abs().to_degrees();
            let metric_acute = metric_cross.min(180.0 - metric_cross) < settings.min_angle_degrees;
            let l1_verts: BTreeSet<usize> = built.boundaries["l1"].iter().copied().collect();
            let l2_verts: BTreeSet<usize> = built.boundaries["l2"].iter().copied().collect();
            let mut checked_non_shell = 0usize;
            for t in &built.mesh.triangles {
                let metric = t.rest.map(|p| settings.to_metric(p));
                if metric_acute {
                    if t.vertices
                        .iter()
                        .any(|v| built.junction_vertices.contains(v))
                    {
                        continue;
                    }
                    let shortest_pair = (0..3)
                        .map(|k| {
                            (
                                t.vertices[k],
                                t.vertices[(k + 1) % 3],
                                metric[k].distance(metric[(k + 1) % 3]),
                            )
                        })
                        .min_by(|a, b| a.2.total_cmp(&b.2))
                        .unwrap();
                    let bridges_acute_legs = (l1_verts.contains(&shortest_pair.0)
                        && l2_verts.contains(&shortest_pair.1))
                        || (l2_verts.contains(&shortest_pair.0)
                            && l1_verts.contains(&shortest_pair.1));
                    if bridges_acute_legs {
                        continue;
                    }
                }
                checked_non_shell += 1;
                for k in 0..3 {
                    let a = metric[(k + 1) % 3] - metric[k];
                    let b = metric[(k + 2) % 3] - metric[k];
                    let deg = a.angle_to(b).abs().to_degrees();
                    assert!(
                        deg + 1e-6 >= settings.min_angle_degrees,
                        "non-junction triangle violated min_angle_degrees ({deg:.3}° < {}°) at {angle_deg}° aniso={}",
                        settings.min_angle_degrees,
                        settings.anisotropy
                    );
                }
            }
            assert!(
                checked_non_shell > 0,
                "must check triangles away from junction"
            );
        }
    }

    // 0.5° crossing against a curved outer edge named "armhole": validate_geometry,
    // grading::apply::check, and build must all reject identically naming "armhole" and "seam_guide",
    // NEVER leaking "@part_...".
    let mut acute_curved = rect_poly(
        0.5,
        0.5,
        MeshingSettings {
            target_edge_m: 0.05,
            ..Default::default()
        },
    );
    acute_curved.edges[1] = "armhole".into();
    acute_curved.curves.insert(
        "armhole".into(),
        [DVec2::new(0.55, 0.16), DVec2::new(0.55, 0.34)],
    );
    let arm_pts = acute_curved.edge_points(1).unwrap();
    let mid_i = arm_pts.len() / 2;
    let p_on = arm_pts[mid_i].lerp(arm_pts[mid_i + 1], 0.5);
    let chord = (arm_pts[mid_i + 1] - arm_pts[mid_i]).normalize();
    let inward = DVec2::new(-chord.y, chord.x);
    let rad05 = 0.5_f64.to_radians();
    let dir05 = (-chord * rad05.cos() + inward * rad05.sin()).normalize();
    acute_curved.lines.push(line(
        "seam_guide",
        &[
            (p_on.x, p_on.y),
            (p_on.x + dir05.x * 0.08, p_on.y + dir05.y * 0.08),
        ],
        false,
    ));

    let e_val = acute_curved
        .validate_geometry()
        .expect_err("0.5° against curved armhole must fail validate_geometry");
    let e_chk = apply::check(&acute_curved)
        .expect_err("0.5° against curved armhole must fail grading::apply::check");
    let e_bld = acute_curved
        .build(&mat)
        .err()
        .expect("0.5° against curved armhole must fail build");
    assert_eq!(e_val, e_chk);
    assert_eq!(e_val, e_bld);
    assert!(
        e_val.contains("armhole"),
        "error should name 'armhole': {e_val}"
    );
    assert!(
        e_val.contains("seam_guide"),
        "error should name 'seam_guide': {e_val}"
    );
    assert!(
        !e_val.contains("@part_"),
        "error must never leak synthetic @part_ label: {e_val}"
    );

    // 0.4 µm near-miss combined with a 0.5° approach (LegacyDisjointWithFallback):
    // compiled validly on base `71da698` (min_area > 1e-14 m²), so validation accepts it and
    // build/triangulate_domain take the unmodified legacy path (bit-identical hashes are guarded
    // in `historical_fixtures_mesh_bit_identically`).
    // 0.4 µm near-miss at 0.5°: passes pre-meshing validation identically to 71da698, but its
    // legacy mesh emits an OGC-degenerate face (< 5e-13 m²), so `build` routes to the arrangement
    // fallback and rejects the < 2.0° junction instead of emitting an undrapable mesh.
    // Meanwhile an 8 µm near-miss at 1.5° whose legacy mesh OGC accepts stays on the unmodified
    // legacy path bit-identically.
    let mut near_valid = rect_poly(
        0.5,
        0.5,
        MeshingSettings {
            target_edge_m: 0.05,
            ..Default::default()
        },
    );
    near_valid
        .lines
        .push(line("base_line", &[(0.10, 0.25), (0.40, 0.25)], false));
    let rad15 = 1.5_f64.to_radians();
    let start_ok = DVec2::new(0.20, 0.25 + 8e-6);
    let end_ok = start_ok + DVec2::new(rad15.cos(), rad15.sin()) * 0.15;
    near_valid.lines.push(line(
        "near_ok",
        &[(start_ok.x, start_ok.y), (end_ok.x, end_ok.y)],
        false,
    ));
    let built_near_ok = near_valid
        .build(&mat)
        .expect("8 µm + 1.5° OGC-valid legacy panel must build via unmodified legacy path");
    assert!(
        built_near_ok.junction_vertices.is_empty(),
        "legacy path produces no arrangement junction vertices"
    );

    let mut near_acute = rect_poly(
        0.5,
        0.5,
        MeshingSettings {
            target_edge_m: 0.05,
            ..Default::default()
        },
    );
    near_acute
        .lines
        .push(line("base_line", &[(0.10, 0.25), (0.40, 0.25)], false));
    let start = DVec2::new(0.20, 0.25 + 4e-7);
    let end = start + DVec2::new(rad05.cos(), rad05.sin()) * 0.15;
    near_acute.lines.push(line(
        "near_acute",
        &[(start.x, start.y), (end.x, end.y)],
        false,
    ));
    near_acute
        .validate_geometry()
        .expect("0.4 µm + 0.5° legacy-disjoint panel must pass validate_geometry");
    apply::check(&near_acute)
        .expect("0.4 µm + 0.5° legacy-disjoint panel must pass grading::apply::check");
    let near_legacy = near_acute.build_legacy_direct(&mat).unwrap();
    let near_x: Vec<DVec3> = near_legacy.mesh.uv.iter().map(|p| p.extend(0.0)).collect();
    let near_tris: Vec<[usize; 3]> = near_legacy
        .mesh
        .triangles
        .iter()
        .map(|t| t.vertices)
        .collect();
    assert!(
        OgcWorld::new(
            &near_x,
            near_tris,
            near_x.len(),
            std::iter::empty::<[usize; 2]>()
        )
        .err()
        .is_some_and(|e| e.contains("OGC degenerate initial face")),
        "0.4 µm + 0.5° legacy mesh must fail OGC initial-face check"
    );
    let built_near_acute = near_acute
        .build(&mat)
        .expect("0.4 µm + 0.5° panel must return legacy mesh when arrangement rejects < 2.0°");
    assert_eq!(built_near_acute.mesh.uv, near_legacy.mesh.uv);
    assert!(built_near_acute.junction_vertices.is_empty());

    // 50 nm near-miss combined with a 0.5° approach: legacy triangulation yields a degenerate
    // `<= 1e-14 m²` sliver (rejected by `build` on `71da698`), so `build`/`triangulate_domain`
    // fall back to the arrangement and surface its `< 2.0°` junction angle error.
    let mut sliver_acute = rect_poly(
        0.5,
        0.5,
        MeshingSettings {
            target_edge_m: 0.05,
            ..Default::default()
        },
    );
    sliver_acute
        .lines
        .push(line("base_line", &[(0.10, 0.25), (0.40, 0.25)], false));
    let s_sliv = DVec2::new(0.20, 0.25 + 5e-8);
    let e_sliv = s_sliv + DVec2::new(rad05.cos(), rad05.sin()) * 0.15;
    sliver_acute.lines.push(line(
        "near_acute",
        &[(s_sliv.x, s_sliv.y), (e_sliv.x, e_sliv.y)],
        false,
    ));
    sliver_acute
        .validate_geometry()
        .expect("50 nm disjoint near-miss passes pre-meshing validate_geometry as on 71da698");
    let sliv_err = sliver_acute
        .build(&mat)
        .err()
        .expect("50 nm + 0.5° sliver triggers fallback arrangement and rejects < 2.0°");
    assert!(
        sliv_err.contains("base_line") && sliv_err.contains("near_acute"),
        "fallback error must name both lines: {sliv_err}"
    );
    let sliv_tri_err = meshing::triangulate_domain(
        &sliver_acute.points,
        &sliver_acute.edges,
        &sliver_acute.holes,
        &sliver_acute.lines,
        &sliver_acute.meshing_settings(),
    )
    .err()
    .expect("triangulate_domain must surface the same fallback error");
    assert_eq!(sliv_tri_err, sliv_err);

    // 50 nm T-approach at 90°: legacy yields a `<= 1e-14 m²` sliver, so the fallback arrangement
    // snaps it cleanly and compiles with 1 junction vertex.
    let mut sliver_ortho = rect_poly(
        0.6,
        0.5,
        MeshingSettings {
            target_edge_m: 0.05,
            ..Default::default()
        },
    );
    sliver_ortho
        .lines
        .push(line("l1", &[(0.10, 0.25), (0.40, 0.25)], false));
    sliver_ortho
        .lines
        .push(line("l2", &[(0.35, 0.25 - 5e-8), (0.35, 0.10)], false));
    let built_sliv_ortho = sliver_ortho
        .build(&mat)
        .expect("50 nm orthogonal near-miss falls back to arrangement and builds cleanly");
    assert_eq!(built_sliv_ortho.junction_vertices.len(), 1);
    assert_manifold_and_ccw(&built_sliv_ortho.mesh);

    // Duplicate poly.edges name in hole.edges or InternalLine.id must be rejected by both
    // validate_geometry and build.
    let mut dup_line = rect_poly(0.5, 0.5, MeshingSettings::default());
    dup_line
        .lines
        .push(line("bottom", &[(0.1, 0.2), (0.4, 0.2)], false));
    assert!(dup_line.validate_geometry().is_err());
    assert!(dup_line.build(&mat).is_err());

    let mut dup_hole = rect_poly(0.5, 0.5, MeshingSettings::default());
    let mut h = cw_hole("h", 0.15, 0.15, 0.35, 0.35);
    h.edges[0] = "top".into();
    dup_hole.holes.push(h);
    assert!(dup_hole.validate_geometry().is_err());
    assert!(dup_hole.build(&mat).is_err());
}

#[test]
fn crossing_lines_and_closed_shapes_preserve_total_area_and_mass() {
    let mat = Material {
        density: 0.25,
        ..Default::default()
    };

    let base_settings = MeshingSettings {
        target_edge_m: 0.04,
        ..Default::default()
    };
    let make_poly = |settings: MeshingSettings| {
        let mut poly = rect_poly(0.8, 0.6, settings);
        poly.holes.push(cw_hole("cutout", 0.55, 0.35, 0.70, 0.50));
        // Two crossing open lines.
        poly.lines
            .push(line("cross_h", &[(0.0, 0.25), (0.50, 0.25)], false));
        poly.lines
            .push(line("cross_v", &[(0.25, 0.0), (0.25, 0.50)], false));
        // Two edge-sharing closed internal rectangles (sharing x = 0.25, y in [0.05, 0.20]).
        poly.lines.push(line(
            "tile_l",
            &[(0.10, 0.05), (0.25, 0.05), (0.25, 0.20), (0.10, 0.20)],
            true,
        ));
        poly.lines.push(line(
            "tile_r",
            &[(0.25, 0.05), (0.40, 0.05), (0.40, 0.20), (0.25, 0.20)],
            true,
        ));
        poly
    };

    let expected_net_area = 0.8 * 0.6 - 0.15 * 0.15;
    let expected_mass = expected_net_area * 0.25;

    // Test triangles, quads, and Rivara RefineZone on the arrangement path.
    let refine_settings = MeshingSettings {
        target_edge_m: 0.05,
        refine: vec![RefineZone {
            triangles: vec![
                [
                    DVec2::new(0.15, 0.15),
                    DVec2::new(0.35, 0.15),
                    DVec2::new(0.35, 0.35),
                ],
                [
                    DVec2::new(0.15, 0.15),
                    DVec2::new(0.35, 0.35),
                    DVec2::new(0.15, 0.35),
                ],
            ],
            edge_m: 0.015,
        }],
        ..Default::default()
    };
    let quad_settings = MeshingSettings {
        target_edge_m: 0.05,
        quads: true,
        ..Default::default()
    };

    for (label, settings) in [
        ("tri", base_settings),
        ("quad", quad_settings),
        ("rivara", refine_settings),
    ] {
        let poly = make_poly(settings);
        let built = poly
            .build(&mat)
            .unwrap_or_else(|e| panic!("{label} build failed: {e}"));
        assert_manifold_and_ccw(&built.mesh);
        let total_area: f64 = built.mesh.triangles.iter().map(|t| t.area).sum();
        let total_mass: f64 = built.mesh.masses.iter().sum();
        assert!(
            (total_area - expected_net_area).abs() < 1e-10,
            "{label}: area {total_area} != {expected_net_area}"
        );
        assert!(
            (total_mass - expected_mass).abs() < 1e-10,
            "{label}: mass {total_mass} != {expected_mass}"
        );
        let edges = mesh_edge_set(&built.mesh);
        for name in ["tile_l", "tile_r"] {
            let chain = &built.boundaries[name];
            assert_chain_connected_and_on_edges(chain, &edges, name);
            assert_eq!(
                chain.first(),
                chain.last(),
                "{label}: {name} must be closed"
            );
            let perim = chain_length(&built.mesh.uv, chain);
            assert!(
                (perim - 0.60).abs() < 1e-10,
                "{label}: {name} perimeter {perim} != 0.60"
            );
        }
    }
}

#[test]
fn quilting_lattice_n_by_m_crossings_meshes_and_preserves_every_chain() {
    let mat = Material::default();

    // (a) 10 x 10 orthogonal lattice reaching exact outline.
    {
        let n = 10usize;
        let w = 0.55;
        let h = 0.55;
        let mut poly = rect_poly(
            w,
            h,
            MeshingSettings {
                target_edge_m: 0.05,
                ..Default::default()
            },
        );
        for i in 1..=n {
            let x = w * (i as f64) / ((n + 1) as f64);
            poly.lines
                .push(line(&format!("v_{i}"), &[(x, 0.0), (x, h)], false));
            let y = h * (i as f64) / ((n + 1) as f64);
            poly.lines
                .push(line(&format!("h_{i}"), &[(0.0, y), (w, y)], false));
        }
        let built = poly.build(&mat).expect("10x10 orthogonal lattice builds");
        assert_manifold_and_ccw(&built.mesh);
        let edges = mesh_edge_set(&built.mesh);

        // Every N*M crossing exists in mesh.uv and junction_vertices.
        for i in 1..=n {
            let x = w * (i as f64) / ((n + 1) as f64);
            for j in 1..=n {
                let y = h * (j as f64) / ((n + 1) as f64);
                let idx = built
                    .mesh
                    .uv
                    .iter()
                    .position(|u| u.distance(DVec2::new(x, y)) < 1e-12)
                    .expect("missing orthogonal crossing vertex");
                assert!(built.junction_vertices.contains(&idx));
            }
        }
        for i in 1..=n {
            let vc = &built.boundaries[&format!("v_{i}")];
            assert_chain_connected_and_on_edges(vc, &edges, &format!("v_{i}"));
            assert!((chain_length(&built.mesh.uv, vc) - h).abs() < 1e-12);
            for pair in vc.windows(2) {
                assert!(built.mesh.uv[pair[1]].y > built.mesh.uv[pair[0]].y);
            }

            let hc = &built.boundaries[&format!("h_{i}")];
            assert_chain_connected_and_on_edges(hc, &edges, &format!("h_{i}"));
            assert!((chain_length(&built.mesh.uv, hc) - w).abs() < 1e-12);
            for pair in hc.windows(2) {
                assert!(built.mesh.uv[pair[1]].x > built.mesh.uv[pair[0]].x);
            }
        }
        let total_area: f64 = built.mesh.triangles.iter().map(|t| t.area).sum();
        assert!((total_area - w * h).abs() < 1e-10);
    }

    // (b) 12 x 12 diagonal (45°) lattice reaching exact outline.
    {
        let n = 12usize;
        let side = 0.65;
        let mut poly = rect_poly(
            side,
            side,
            MeshingSettings {
                target_edge_m: 0.05,
                ..Default::default()
            },
        );
        let mut expected_lengths: Vec<(String, f64)> = Vec::new();
        // Diagonal family +45°: y - x = c, clipped to [0, side]^2.
        for k in 0..n {
            let c = -0.44 + (k as f64) * (0.88 / (n - 1) as f64);
            let p0 = if c >= 0.0 {
                DVec2::new(0.0, c)
            } else {
                DVec2::new(-c, 0.0)
            };
            let p1 = if side + c <= side {
                DVec2::new(side, side + c)
            } else {
                DVec2::new(side - c, side)
            };
            let id = format!("dp_{k}");
            expected_lengths.push((id.clone(), p0.distance(p1)));
            poly.lines
                .push(line(&id, &[(p0.x, p0.y), (p1.x, p1.y)], false));
        }
        // Diagonal family -45°: x + y = s, clipped to [0, side]^2.
        for k in 0..n {
            let s = 0.21 + (k as f64) * (0.88 / (n - 1) as f64);
            let p0 = if s <= side {
                DVec2::new(0.0, s)
            } else {
                DVec2::new(s - side, side)
            };
            let p1 = if s <= side {
                DVec2::new(s, 0.0)
            } else {
                DVec2::new(side, s - side)
            };
            let id = format!("dm_{k}");
            expected_lengths.push((id.clone(), p0.distance(p1)));
            poly.lines
                .push(line(&id, &[(p0.x, p0.y), (p1.x, p1.y)], false));
        }
        let built = poly.build(&mat).expect("12x12 diagonal lattice builds");
        assert_manifold_and_ccw(&built.mesh);
        let edges = mesh_edge_set(&built.mesh);
        for (id, len) in &expected_lengths {
            let chain = &built.boundaries[id];
            assert_chain_connected_and_on_edges(chain, &edges, id);
            assert!(
                (chain_length(&built.mesh.uv, chain) - len).abs() < 1e-12,
                "{id}: length mismatch"
            );
        }
        let total_area: f64 = built.mesh.triangles.iter().map(|t| t.area).sum();
        assert!((total_area - side * side).abs() < 1e-10);
    }
}

#[test]
fn collinear_overlapping_lines_and_sub_tolerance_near_misses_mesh_cleanly() {
    let mat = Material::default();
    let settings = MeshingSettings::default();

    // (a) Two closed squares sharing an edge.
    {
        let mut poly = rect_poly(0.6, 0.5, settings.clone());
        poly.lines.push(line(
            "sq_a",
            &[(0.1, 0.1), (0.3, 0.1), (0.3, 0.3), (0.1, 0.3)],
            true,
        ));
        poly.lines.push(line(
            "sq_b",
            &[(0.3, 0.1), (0.5, 0.1), (0.5, 0.3), (0.3, 0.3)],
            true,
        ));
        let built = poly.build(&mat).expect("edge-sharing squares build");
        assert_manifold_and_ccw(&built.mesh);
        assert!(built.mesh.uv.len() <= settings.max_vertices);
        let shared_a: BTreeSet<usize> = built.boundaries["sq_a"].iter().copied().collect();
        let shared_b: BTreeSet<usize> = built.boundaries["sq_b"].iter().copied().collect();
        assert!(shared_a.intersection(&shared_b).count() >= 2);
    }

    // (b) Internal line overlapping part of the outer contour.
    {
        let mut poly = rect_poly(0.6, 0.5, settings.clone());
        poly.lines.push(line(
            "along_bottom",
            &[(0.1, 0.0), (0.4, 0.0), (0.4, 0.2)],
            false,
        ));
        let built = poly
            .build(&mat)
            .expect("line overlapping outer contour builds");
        assert_manifold_and_ccw(&built.mesh);
        let edges = mesh_edge_set(&built.mesh);
        assert_chain_connected_and_on_edges(
            &built.boundaries["along_bottom"],
            &edges,
            "along_bottom",
        );
    }

    // (c) 0.4 µm equal-priority line-to-line near-miss at 12° and 50 nm T-approach.
    {
        let mut poly = rect_poly(0.6, 0.5, settings.clone());
        poly.lines
            .push(line("main_l", &[(0.10, 0.25), (0.50, 0.25)], false));
        let a12 = 12.0_f64.to_radians();
        poly.lines.push(line(
            "nm_12deg",
            &[
                (0.20, 0.25 + 4e-7),
                (0.20 + 0.15 * a12.cos(), 0.25 + 4e-7 + 0.15 * a12.sin()),
            ],
            false,
        ));
        poly.lines
            .push(line("nm_50nm", &[(0.35, 0.25 - 5e-8), (0.35, 0.10)], false));
        let built = poly
            .build(&mat)
            .expect("0.4 µm and 50 nm near-misses build within default budget");
        assert_manifold_and_ccw(&built.mesh);
        assert!(built.mesh.uv.len() <= settings.max_vertices);
    }

    // (d) Valid v0.2.8 pattern with 5 µm disjoint gap, 5 µm short outer edge, and two holes
    // 5 µm apart: takes legacy Fast Path B with zero snapping, empty junction_vertices,
    // non-pinching holes, and bit-identical outer vertices.
    {
        let mut poly = PolygonPattern {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(0.5, 0.0),
                DVec2::new(0.5, 0.5),
                DVec2::new(5e-6, 0.5), // 5 µm short outer edge to (0.0, 0.5)
                DVec2::new(0.0, 0.5),
            ],
            edges: vec![
                "bottom".into(),
                "right".into(),
                "top".into(),
                "tiny_top".into(),
                "left".into(),
            ],
            subdivisions: 0,
            meshing: Some(MeshingSettings {
                target_edge_m: 0.05,
                ..Default::default()
            }),
            curves: BTreeMap::new(),
            holes: vec![
                cw_hole("ha", 0.08, 0.08, 0.18, 0.18),
                cw_hole("hb", 0.18 + 5e-6, 0.18, 0.28, 0.28),
            ],
            lines: vec![line("gap5um", &[(0.35, 5e-6), (0.35, 0.35)], false)],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        let expected_outer = poly.points.clone();
        let built = poly
            .build(&mat)
            .expect("valid v0.2.8 5 µm-gap pattern compiles via legacy Fast Path B");
        assert_manifold_and_ccw(&built.mesh);
        assert!(
            built.junction_vertices.is_empty(),
            "legacy Fast Path B must leave junction_vertices empty"
        );
        // Line endpoint was NOT snapped to y = 0.0 (stays at y = 5e-6).
        let line_chain = &built.boundaries["gap5um"];
        let y_min = line_chain
            .iter()
            .map(|&v| built.mesh.uv[v].y)
            .fold(f64::INFINITY, f64::min);
        assert!(
            (y_min - 5e-6).abs() < 1e-12,
            "legacy Fast Path B must not snap 5 µm disjoint gap, got y_min={y_min}"
        );
        for &p in &expected_outer {
            assert!(
                built.mesh.uv.iter().any(|u| u.distance(p) < 1e-12),
                "outer vertex {p:?} preserved"
            );
        }
        // Two holes 5 µm apart with no lines at all also stay strictly LegacyDisjoint.
        poly.lines.clear();
        let holes_only = poly.build(&mat).expect("5 µm holes without lines compile");
        assert!(holes_only.junction_vertices.is_empty());
        assert_manifold_and_ccw(&holes_only.mesh);
    }
}

#[test]
fn holes_reject_overlap_shared_edge_and_pinch_while_closed_shapes_share_edges() {
    let mat = Material::default();
    let settings = MeshingSettings {
        target_edge_m: 0.05,
        ..Default::default()
    };

    // Disallowed hole matrix: every case must return Err across validate_geometry, check, build.
    let bad_hole_cases: Vec<(&str, Vec<Hole>)> = vec![
        (
            "overlapping holes",
            vec![
                cw_hole("h1", 0.10, 0.10, 0.30, 0.30),
                cw_hole("h2", 0.20, 0.20, 0.40, 0.40),
            ],
        ),
        (
            "nested holes",
            vec![
                cw_hole("h1", 0.10, 0.10, 0.40, 0.40),
                cw_hole("h2", 0.18, 0.18, 0.32, 0.32),
            ],
        ),
        (
            "edge-sharing holes",
            vec![
                cw_hole("h1", 0.10, 0.10, 0.25, 0.30),
                cw_hole("h2", 0.25, 0.10, 0.40, 0.30),
            ],
        ),
        (
            "vertex-pinching holes",
            vec![
                cw_hole("h1", 0.10, 0.10, 0.25, 0.25),
                cw_hole("h2", 0.25, 0.25, 0.40, 0.40),
            ],
        ),
        (
            "hole touching outer contour",
            vec![cw_hole("h1", 0.0, 0.15, 0.20, 0.35)],
        ),
    ];

    for (label, holes) in bad_hole_cases {
        let mut poly = rect_poly(0.6, 0.6, settings.clone());
        poly.holes = holes;
        assert!(
            poly.validate_geometry().is_err(),
            "{label} must fail validate_geometry"
        );
        assert!(
            apply::check(&poly).is_err(),
            "{label} must fail grading::apply::check"
        );
        assert!(poly.build(&mat).is_err(), "{label} must fail build");
    }

    // Allowed closed-shape matrix: edge-sharing, crossing, outer-sharing, and hole-rim-touching.
    let mut good = rect_poly(0.8, 0.6, settings);
    good.holes.push(cw_hole("h", 0.55, 0.15, 0.70, 0.35));
    // Edge-sharing closed internal shapes.
    good.lines.push(line(
        "s1",
        &[(0.0, 0.10), (0.20, 0.10), (0.20, 0.30), (0.0, 0.30)],
        true,
    ));
    good.lines.push(line(
        "s2",
        &[(0.20, 0.10), (0.40, 0.10), (0.40, 0.30), (0.20, 0.30)],
        true,
    ));
    // Crossing closed internal shape.
    good.lines.push(line(
        "s_cross",
        &[(0.15, 0.20), (0.35, 0.20), (0.35, 0.45), (0.15, 0.45)],
        true,
    ));
    // Closed shape sharing an edge with the hole rim (stays strictly in material).
    good.lines.push(line(
        "s_hole_rim",
        &[(0.42, 0.15), (0.55, 0.15), (0.55, 0.35), (0.42, 0.35)],
        true,
    ));

    let built = good
        .build(&mat)
        .expect("allowed closed-shape matrix builds");
    assert_manifold_and_ccw(&built.mesh);
    let area: f64 = built.mesh.triangles.iter().map(|t| t.area).sum();
    let expected = 0.8 * 0.6 - 0.15 * 0.20;
    assert!((area - expected).abs() < 1e-10);
}

#[test]
fn graded_curved_panel_keeps_zero_gap_endpoints_and_tangents_on_outline() {
    // Curved-armhole panel: bottom (0,0)->(0.4,0), right/armhole (0.4,0)->(0.4,0.5) curved,
    // top/shoulder (0.4,0.5)->(0,0.5) straight, left (0,0.5)->(0,0) straight.
    let mut base = PolygonPattern {
        points: vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.4, 0.0),
            DVec2::new(0.4, 0.5),
            DVec2::new(0.0, 0.5),
        ],
        edges: vec![
            "hem".into(),
            "armhole".into(),
            "shoulder".into(),
            "center".into(),
        ],
        subdivisions: 0,
        meshing: Some(MeshingSettings {
            target_edge_m: 0.04,
            ..Default::default()
        }),
        curves: BTreeMap::from([(
            "armhole".into(),
            [DVec2::new(0.32, 0.16), DVec2::new(0.30, 0.34)],
        )]),
        holes: vec![cw_hole("h", 0.08, 0.08, 0.16, 0.16)],
        lines: vec![],
        target_lengths: BTreeMap::new(),
        seam_allowances: BTreeMap::new(),
        notches: BTreeMap::new(),
        corner_treatments: BTreeMap::new(),
    };

    let arm_cubic = [
        base.points[1],
        base.curves["armhole"][0],
        base.curves["armhole"][1],
        base.points[2],
    ];
    let arm_pts = base.edge_points(1).unwrap();
    let p_arm_mid = curves::arclength_point(&arm_pts, 0.5);

    // (a) Straight zero-gap line ending on the cubic armhole and line ending on hole rim.
    base.lines.push(line(
        "straight_arm",
        &[(0.12, 0.25), (p_arm_mid.x, p_arm_mid.y)],
        false,
    ));
    base.lines
        .push(line("to_hole", &[(0.16, 0.12), (0.24, 0.12)], false));

    // (b) Curved internal line starting at the straight-shoulder / bumped-armhole corner
    // (0.4, 0.5) with tangent aligned to the armhole curve, and ending mid-armhole.
    let p_arm_q = curves::arclength_point(&arm_pts, 0.35);
    let arm_end_deriv = 3.0 * (arm_cubic[3] - arm_cubic[2]);
    base.lines.push(InternalLine {
        id: "corner_curved".into(),
        points: vec![base.points[2], DVec2::new(0.24, 0.32), p_arm_q],
        tangents: vec![
            -arm_end_deriv * 0.15,
            DVec2::new(-0.02, -0.04),
            DVec2::new(0.02, -0.02),
        ],
        closed: false,
        group: None,
    });

    // (c1) Full-edge curved internal line sharing the entire curved armhole edge
    // (exact cubic handles -> reproduces exact graded cubic with 0.0 m bow).
    base.lines.push(InternalLine {
        id: "full_arm_curve".into(),
        points: vec![arm_cubic[0], arm_cubic[3]],
        tangents: vec![arm_cubic[1] - arm_cubic[0], arm_cubic[3] - arm_cubic[2]],
        closed: false,
        group: None,
    });

    // (d) Strictly interior curved ellipse (tangents != ZERO -> transformed by J_field)
    // and strictly interior straight line (tangents == ZERO -> bit-identical to field.map).
    let ellipse = shapes2d::internal_shape(
        "inner_ellipse".into(),
        InternalShapeKind::Ellipse,
        DVec2::new(0.18, 0.36),
        DVec2::new(0.08, 0.05),
    )
    .unwrap();
    base.lines.push(ellipse);
    base.lines
        .push(line("inner_straight", &[(0.06, 0.22), (0.14, 0.28)], false));

    // Verify base size itself compiles.
    base.build(&Material::default())
        .expect("base curved panel compiles");

    // Set up S / M (base) / L grading with point rules + curve-bump rule on armhole.
    let mut grading = Grading::new("body", &["S", "M", "L"], 1).unwrap();
    let group_id = grading.groups[0].id.clone();
    grading.assign(&["p0".into()], &group_id).unwrap();
    let group = grading.groups[0].clone();
    let mut rules = PanelRules::default();
    rules.points.insert(
        "armhole".into(),
        Rule {
            deltas: BTreeMap::new(),
            step: Some(DVec2::new(0.03, 0.0)),
        },
    );
    rules.points.insert(
        "shoulder".into(),
        Rule {
            deltas: BTreeMap::new(),
            step: Some(DVec2::new(0.03, 0.04)),
        },
    );
    rules.points.insert(
        "center".into(),
        Rule {
            deltas: BTreeMap::new(),
            step: Some(DVec2::new(0.0, 0.04)),
        },
    );
    // Curve-bump rule on armhole shifts tau_graded != tau_base!
    rules.curves.insert(
        "armhole".into(),
        Rule {
            deltas: BTreeMap::new(),
            step: Some(DVec2::new(-0.020, 0.012)),
        },
    );
    grading.panels.insert("p0".into(), rules.clone());

    let mut template = single_panel_template(base.clone(), 0.2);
    template.grading = Some(grading);

    for size in &group.sizes {
        let graded = grade_polygon(&base, Some(&rules), &group, &size.id)
            .unwrap_or_else(|e| panic!("grade_polygon failed in size {}: {e}", size.name));
        assert!(
            graded.problem.is_none(),
            "size {} reported grading problem: {:?}",
            size.name,
            graded.problem
        );

        // Compile full graded template in every size!
        let graded_t = template_in_size(&template, &group.id, &size.id).unwrap();
        let compiled = graded_t.compile().unwrap_or_else(|e| {
            panic!("graded template failed compile in size {}: {e}", size.name)
        });
        assert_manifold_and_ccw(&compiled.mesh);

        if !group.is_base(&size.id) {
            // Corner anchor mapped to exact graded corner out.points[2].
            let corner_line = graded
                .polygon
                .lines
                .iter()
                .find(|l| l.id == "corner_curved")
                .unwrap();
            assert_eq!(corner_line.points[0], graded.polygon.points[2]);

            // Zero-gap endpoint on curved armhole sits at distance 0 on graded armhole polyline.
            let straight_arm = graded
                .polygon
                .lines
                .iter()
                .find(|l| l.id == "straight_arm")
                .unwrap();
            let graded_arm = graded.polygon.edge_points(1).unwrap();
            let dist_to_arm = graded_arm
                .windows(2)
                .map(|w| {
                    let d = w[1] - w[0];
                    let t = ((straight_arm.points[1] - w[0]).dot(d)
                        / d.length_squared().max(1e-30))
                    .clamp(0.0, 1.0);
                    straight_arm.points[1].distance(w[0] + d * t)
                })
                .fold(f64::INFINITY, f64::min);
            assert!(
                dist_to_arm < 1e-12,
                "size {}: graded endpoint drifted {dist_to_arm} from curved armhole",
                size.name
            );

            // Strictly interior curved ellipse transforms tangents with the grading field.
            let base_ell = base.lines.iter().find(|l| l.id == "inner_ellipse").unwrap();
            let graded_ell = graded
                .polygon
                .lines
                .iter()
                .find(|l| l.id == "inner_ellipse")
                .unwrap();
            let changed = base_ell
                .tangents
                .iter()
                .zip(&graded_ell.tangents)
                .any(|(a, b)| a.distance(*b) > 1e-4);
            assert!(
                changed,
                "size {}: interior curved ellipse tangents must transform with grading field",
                size.name
            );

            // Strictly interior straight line remains bit-identical to field.map.
            let base_str = base
                .lines
                .iter()
                .find(|l| l.id == "inner_straight")
                .unwrap();
            let graded_str = graded
                .polygon
                .lines
                .iter()
                .find(|l| l.id == "inner_straight")
                .unwrap();
            for (bp, gp) in base_str.points.iter().zip(&graded_str.points) {
                let expected = graded.field.map(*bp);
                assert_eq!(gp.x.to_bits(), expected.x.to_bits());
                assert_eq!(gp.y.to_bits(), expected.y.to_bits());
            }
            assert!(graded_str.tangents.iter().all(|t| *t == DVec2::ZERO));
        }
    }

    // Also verify a symmetric-handle curved closed outline (capsule with explicit cubic edges)
    // copied via `shapes2d::outline_to_shape` (taking the exact symmetric-handle cubic path)
    // grades with zero bow across S, M, L under point + curve-bump rules that preserve C1
    // handle symmetry (`(4/3) * bump == (1/3) * delta_y`).
    let mut smooth_poly = PolygonPattern {
        points: vec![
            DVec2::new(0.40, 0.10),
            DVec2::new(0.40, 0.40),
            DVec2::new(0.00, 0.40),
            DVec2::new(0.00, 0.10),
        ],
        edges: vec![
            "e_right".into(),
            "e_top".into(),
            "e_left".into(),
            "e_bottom".into(),
        ],
        subdivisions: 0,
        meshing: Some(MeshingSettings {
            target_edge_m: 0.04,
            ..Default::default()
        }),
        curves: BTreeMap::from([
            (
                "e_right".into(),
                [DVec2::new(0.40, 0.20), DVec2::new(0.40, 0.30)],
            ),
            (
                "e_top".into(),
                [DVec2::new(0.40, 0.50), DVec2::new(0.00, 0.50)],
            ),
            (
                "e_left".into(),
                [DVec2::new(0.00, 0.30), DVec2::new(0.00, 0.20)],
            ),
            (
                "e_bottom".into(),
                [DVec2::new(0.00, 0.00), DVec2::new(0.40, 0.00)],
            ),
        ]),
        holes: vec![],
        lines: vec![],
        target_lengths: BTreeMap::new(),
        seam_allowances: BTreeMap::new(),
        notches: BTreeMap::new(),
        corner_treatments: BTreeMap::new(),
    };
    let copied = shapes2d::outline_to_shape("copied_outline".into(), &smooth_poly).unwrap();
    assert_eq!(
        copied.points.len(),
        4,
        "symmetric outline takes exact cubic path"
    );
    smooth_poly.lines.push(copied);
    let mut sm_grading = Grading::new("capsule", &["S", "M", "L"], 1).unwrap();
    let sm_gid = sm_grading.groups[0].id.clone();
    sm_grading.assign(&["p0".into()], &sm_gid).unwrap();
    let sm_group = sm_grading.groups[0].clone();
    let mut sm_rules = PanelRules::default();
    sm_rules.points.insert(
        "e_top".into(),
        Rule {
            deltas: BTreeMap::new(),
            step: Some(DVec2::new(0.0, 0.03)),
        },
    );
    sm_rules.points.insert(
        "e_left".into(),
        Rule {
            deltas: BTreeMap::new(),
            step: Some(DVec2::new(0.0, 0.03)),
        },
    );
    sm_rules.curves.insert(
        "e_top".into(),
        Rule {
            deltas: BTreeMap::new(),
            step: Some(DVec2::new(0.0, 0.0075)),
        },
    );
    sm_rules.curves.insert(
        "e_bottom".into(),
        Rule {
            deltas: BTreeMap::new(),
            step: Some(DVec2::new(0.0, -0.0075)),
        },
    );
    sm_grading.panels.insert("p0".into(), sm_rules.clone());
    let mut sm_template = single_panel_template(smooth_poly.clone(), 0.2);
    sm_template.grading = Some(sm_grading);
    for size in &sm_group.sizes {
        let graded = grade_polygon(&smooth_poly, Some(&sm_rules), &sm_group, &size.id).unwrap();
        assert!(
            graded.problem.is_none(),
            "smooth outline_to_shape size {} problem: {:?}",
            size.name,
            graded.problem
        );
        let gt = template_in_size(&sm_template, &sm_group.id, &size.id).unwrap();
        let compiled = gt.compile().expect("smooth graded template compiles");
        assert_manifold_and_ccw(&compiled.mesh);
    }

    // And verify both a de Casteljau sub-arc (testing sub_arc_ratio + tau_graded != tau_base)
    // and a `shape_from_ring`-backed curved shape sharing a curved edge grade cleanly within
    // the arrangement's 1..10 µm collinear band across S, M, L.
    let mut ring_poly = PolygonPattern {
        points: vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.4, 0.0),
            DVec2::new(0.4, 0.5),
            DVec2::new(0.0, 0.5),
        ],
        edges: vec![
            "hem".into(),
            "armhole".into(),
            "shoulder".into(),
            "center".into(),
        ],
        subdivisions: 0,
        meshing: Some(MeshingSettings {
            target_edge_m: 0.04,
            ..Default::default()
        }),
        curves: BTreeMap::from([(
            "armhole".into(),
            [DVec2::new(0.39, 0.16), DVec2::new(0.388, 0.34)],
        )]),
        holes: vec![],
        lines: vec![],
        target_lengths: BTreeMap::new(),
        seam_allowances: BTreeMap::new(),
        notches: BTreeMap::new(),
        corner_treatments: BTreeMap::new(),
    };
    let rc = [
        ring_poly.points[1],
        ring_poly.curves["armhole"][0],
        ring_poly.curves["armhole"][1],
        ring_poly.points[2],
    ];
    let rm0 = rc[0].lerp(rc[1], 0.5);
    let rm1 = rc[1].lerp(rc[2], 0.5);
    let rm2 = rc[2].lerp(rc[3], 0.5);
    let rq0 = rm0.lerp(rm1, 0.5);
    let rq1 = rm1.lerp(rm2, 0.5);
    let rr = rq0.lerp(rq1, 0.5);
    let ring_copy = shapes2d::outline_to_shape("ring_copy".into(), &ring_poly).unwrap();
    assert!(
        ring_copy.points.len() > 4,
        "asymmetric corner uses shape_from_ring"
    );
    let mut sub_arc_poly = ring_poly.clone();
    sub_arc_poly.lines.push(InternalLine {
        id: "sub_arc_arm".into(),
        points: vec![rr, rc[3]],
        tangents: vec![rq1 - rr, rc[3] - rm2],
        closed: false,
        group: None,
    });
    ring_poly.lines.push(ring_copy);

    let mut rp_rules = PanelRules::default();
    rp_rules.points.insert(
        "armhole".into(),
        Rule {
            deltas: BTreeMap::new(),
            step: Some(DVec2::new(0.04, 0.0)),
        },
    );
    rp_rules.points.insert(
        "shoulder".into(),
        Rule {
            deltas: BTreeMap::new(),
            step: Some(DVec2::new(0.04, 0.05)),
        },
    );
    rp_rules.points.insert(
        "center".into(),
        Rule {
            deltas: BTreeMap::new(),
            step: Some(DVec2::new(0.0, 0.05)),
        },
    );
    let mut sub_rules = rp_rules.clone();
    sub_rules.curves.insert(
        "armhole".into(),
        Rule {
            deltas: BTreeMap::new(),
            step: Some(DVec2::new(-0.002, 0.0002)),
        },
    );
    for size in &group.sizes {
        let graded_sub = grade_polygon(&sub_arc_poly, Some(&sub_rules), &group, &size.id).unwrap();
        assert!(
            graded_sub.problem.is_none(),
            "sub_arc grade size {} problem: {:?}",
            size.name,
            graded_sub.problem
        );
        graded_sub
            .polygon
            .build(&Material::default())
            .expect("graded sub_arc builds cleanly");

        let graded_ring = grade_polygon(&ring_poly, Some(&rp_rules), &group, &size.id).unwrap();
        assert!(
            graded_ring.problem.is_none(),
            "shape_from_ring grade size {} problem: {:?}",
            size.name,
            graded_ring.problem
        );
        graded_ring
            .polygon
            .build(&Material::default())
            .expect("graded shape_from_ring builds cleanly");
    }
}

#[test]
fn performance_200_crossing_lines_quilting_grid() {
    let mat = Material::default();
    let settings = MeshingSettings::default(); // 25 mm target_edge_m, max_vertices = 20_000.
    let mut poly = rect_poly(1.0, 1.0, settings.clone());
    // 100 x 100 orthogonal quilting grid (200 lines, 10,000 crossings, 400 outline T-junctions).
    for i in 1..=100 {
        let c = i as f64 / 101.0;
        poly.lines
            .push(line(&format!("v_{i}"), &[(c, 0.0), (c, 1.0)], false));
        poly.lines
            .push(line(&format!("h_{i}"), &[(0.0, c), (1.0, c)], false));
    }

    let t0 = Instant::now();
    let built = poly
        .build(&mat)
        .expect("100x100 quilting grid compiles inside default 20_000-vertex budget");
    let elapsed = t0.elapsed();
    eprintln!(
        "performance_200_crossing_lines_quilting_grid: {} vertices, {} triangles, {} junctions in {:.3} s",
        built.mesh.uv.len(),
        built.mesh.triangles.len(),
        built.junction_vertices.len(),
        elapsed.as_secs_f64()
    );

    assert_eq!(built.mesh.uv.len(), 10_404);
    assert_eq!(built.mesh.triangles.len(), 20_402);
    assert_eq!(built.junction_vertices.len(), 10_400);
    assert_manifold_and_ccw(&built.mesh);
    let area: f64 = built.mesh.triangles.iter().map(|t| t.area).sum();
    assert!((area - 1.0).abs() < 1e-10);
}

#[test]
fn narrow_outline_slit_and_dart_hole_corners_are_not_junctions() {
    let mat = Material::default();
    let settings = MeshingSettings::default(); // 25 mm target_edge_m, max_vertices = 20_000.

    let make_slit_panel = || PolygonPattern {
        points: vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.3, 0.0),
            DVec2::new(0.3, 0.3),
            DVec2::new(0.1501, 0.3),
            DVec2::new(0.15, 0.18),
            DVec2::new(0.1499, 0.3),
            DVec2::new(0.0, 0.3),
        ],
        edges: vec![
            "bottom".into(),
            "right".into(),
            "top_r".into(),
            "s1".into(),
            "s2".into(),
            "top_l".into(),
            "left".into(),
        ],
        subdivisions: 0,
        meshing: Some(settings.clone()),
        curves: BTreeMap::new(),
        holes: vec![],
        lines: vec![],
        target_lengths: BTreeMap::new(),
        seam_allowances: BTreeMap::new(),
        notches: BTreeMap::new(),
        corner_treatments: BTreeMap::new(),
    };

    // Baseline: no lines and one disjoint line compile cleanly.
    let slit_no_lines = make_slit_panel();
    let built_no_lines = slit_no_lines
        .build(&mat)
        .expect("narrow slit with no lines must compile");
    assert_manifold_and_ccw(&built_no_lines.mesh);

    let mut slit_one_line = make_slit_panel();
    slit_one_line
        .lines
        .push(line("l1", &[(0.05, 0.075), (0.10, 0.075)], false));
    let built_one_line = slit_one_line
        .build(&mat)
        .expect("narrow slit with one line must compile");
    assert_manifold_and_ccw(&built_one_line.mesh);

    // (1) Narrow slit with two small lines crossing at (0.075, 0.075), far from the slit.
    let mut slit_far = make_slit_panel();
    slit_far
        .lines
        .push(line("h", &[(0.05, 0.075), (0.10, 0.075)], false));
    slit_far
        .lines
        .push(line("v", &[(0.075, 0.05), (0.075, 0.10)], false));
    slit_far
        .validate_geometry()
        .expect("slit with far crossing must validate");
    apply::check(&slit_far).expect("slit with far crossing must pass apply::check");
    let built_far = slit_far
        .build(&mat)
        .expect("slit with far crossing must build");
    assert_manifold_and_ccw(&built_far.mesh);
    assert_eq!(built_far.junction_vertices.len(), 1);

    // (2) Narrow slit with an internal line crossing close to the slit tip (0.15, 0.18).
    let mut slit_near = make_slit_panel();
    slit_near
        .lines
        .push(line("near_h", &[(0.12, 0.175), (0.18, 0.175)], false));
    slit_near
        .lines
        .push(line("near_v", &[(0.15, 0.15), (0.15, 0.178)], false));
    slit_near
        .validate_geometry()
        .expect("slit with crossing close to tip must validate");
    apply::check(&slit_near).expect("slit with crossing close to tip must pass apply::check");
    let built_near = slit_near
        .build(&mat)
        .expect("slit with crossing close to tip must build");
    assert_manifold_and_ccw(&built_near.mesh);
    assert_eq!(built_near.junction_vertices.len(), 1);

    // (3) Narrow dart-like HOLE (0.10° tips) with two crossing lines elsewhere.
    let mut dart_hole = rect_poly(0.3, 0.3, settings.clone());
    dart_hole.holes.push(Hole {
        // Clockwise dart diamond: tips at (0.22, 0.05) and (0.22, 0.25), width 0.2 mm at mid.
        points: vec![
            DVec2::new(0.22, 0.05),
            DVec2::new(0.2199, 0.15),
            DVec2::new(0.22, 0.25),
            DVec2::new(0.2201, 0.15),
        ],
        edges: vec!["d_bl".into(), "d_tl".into(), "d_tr".into(), "d_br".into()],
    });
    dart_hole
        .lines
        .push(line("h", &[(0.05, 0.075), (0.10, 0.075)], false));
    dart_hole
        .lines
        .push(line("v", &[(0.075, 0.05), (0.075, 0.10)], false));
    dart_hole
        .validate_geometry()
        .expect("narrow dart-like hole with crossing must validate");
    apply::check(&dart_hole).expect("narrow dart-like hole with crossing must pass apply::check");
    let built_hole = dart_hole
        .build(&mat)
        .expect("narrow dart-like hole with crossing must build");
    assert_manifold_and_ccw(&built_hole.mesh);
    assert_eq!(built_hole.junction_vertices.len(), 1);

    // (4) An internal line meeting an outline edge at < 2° is STILL rejected.
    let mut line_acute_outline = rect_poly(0.3, 0.3, settings.clone());
    let rad = 1.0_f64.to_radians();
    line_acute_outline.lines.push(line(
        "shallow_edge_hit",
        &[(0.05, 0.0), (0.05 + 0.15 * rad.cos(), 0.15 * rad.sin())],
        false,
    ));
    let err_val = line_acute_outline
        .validate_geometry()
        .expect_err("line meeting outline at 1.0° must still be rejected");
    assert!(
        err_val.contains("bottom") && err_val.contains("shallow_edge_hit"),
        "error must name both outline edge and internal line: {err_val}"
    );
    assert_eq!(apply::check(&line_acute_outline).unwrap_err(), err_val);
    assert_eq!(line_acute_outline.build(&mat).err().unwrap(), err_val);

    // (5) Narrow slit with anisotropy where metric angle is also < 1.0° (and a line touching
    // the slit tip cleanly from inside the fabric at ~180° from the slit walls).
    let mut slit_aniso = make_slit_panel();
    slit_aniso.meshing = Some(MeshingSettings {
        target_edge_m: 0.025,
        anisotropy: 2.0,
        axis_degrees: 0.0,
        ..Default::default()
    });
    slit_aniso
        .lines
        .push(line("stem", &[(0.15, 0.10), (0.15, 0.18)], false));
    slit_aniso
        .lines
        .push(line("bar", &[(0.10, 0.14), (0.20, 0.14)], false));
    let built_aniso = slit_aniso
        .build(&mat)
        .expect("anisotropic slit with stem touching tip cleanly must build");
    assert_manifold_and_ccw(&built_aniso.mesh);
    assert_eq!(built_aniso.junction_vertices.len(), 2);
}

#[test]
fn validation_parity_across_all_four_entry_points() {
    let mat = Material::default();
    let assert_all_err = |label: &str, poly: &PolygonPattern| {
        assert!(
            poly.validate_geometry().is_err(),
            "{label}: validate_geometry must reject"
        );
        assert!(
            apply::check(poly).is_err(),
            "{label}: grading::apply::check must reject"
        );
        assert!(
            poly.build(&mat).is_err(),
            "{label}: PolygonPattern::build must reject"
        );
        assert!(
            meshing::triangulate_domain(
                &poly.points,
                &poly.edges,
                &poly.holes,
                &poly.lines,
                &poly.meshing_settings(),
            )
            .is_err(),
            "{label}: meshing::triangulate_domain must reject"
        );
    };

    // Row (a): invalid MeshingSettings (min_angle_degrees: 45.0) + 1 disjoint line (LegacyDisjoint).
    let bad_settings = MeshingSettings {
        min_angle_degrees: 45.0,
        ..Default::default()
    };
    let mut row_a = rect_poly(0.5, 0.5, bad_settings.clone());
    row_a
        .lines
        .push(line("l1", &[(0.10, 0.25), (0.40, 0.25)], false));
    assert_all_err("(a) invalid settings + 1 disjoint line", &row_a);

    // Row (a'): same invalid MeshingSettings + 2 crossing lines (Arranged).
    let mut row_ap = rect_poly(0.5, 0.5, bad_settings);
    row_ap
        .lines
        .push(line("l1", &[(0.10, 0.25), (0.40, 0.25)], false));
    row_ap
        .lines
        .push(line("l2", &[(0.25, 0.10), (0.25, 0.40)], false));
    assert_all_err("(a') invalid settings + 2 crossing lines", &row_ap);

    // Row (b): duplicate outer edge name + 0 lines, + 1 disjoint line, + 2 crossing lines.
    for (tag, extra_lines) in [
        ("(b0) duplicate outer name + 0 lines", vec![]),
        (
            "(b1) duplicate outer name + 1 disjoint line",
            vec![line("l1", &[(0.10, 0.25), (0.40, 0.25)], false)],
        ),
        (
            "(b2) duplicate outer name + 2 crossing lines",
            vec![
                line("l1", &[(0.10, 0.25), (0.40, 0.25)], false),
                line("l2", &[(0.25, 0.10), (0.25, 0.40)], false),
            ],
        ),
    ] {
        let mut p = rect_poly(0.5, 0.5, MeshingSettings::default());
        p.edges = vec![
            "bottom".into(),
            "bottom".into(),
            "top".into(),
            "left".into(),
        ];
        p.lines = extra_lines;
        assert_all_err(tag, &p);
    }

    // Row (c): tiny positive area [0, 1e-4]^2 (area = 1e-8 m²) + 0 lines (LegacyDisjoint).
    let row_c = rect_poly(1e-4, 1e-4, MeshingSettings::default());
    assert_all_err("(c) tiny 1e-8 m² area + 0 lines", &row_c);

    // Row (c'): same [0, 1e-4]^2 + 2 crossing lines (Arranged).
    let mut row_cp = rect_poly(1e-4, 1e-4, MeshingSettings::default());
    row_cp
        .lines
        .push(line("l1", &[(2e-5, 5e-5), (8e-5, 5e-5)], false));
    row_cp
        .lines
        .push(line("l2", &[(5e-5, 2e-5), (5e-5, 8e-5)], false));
    assert_all_err("(c') tiny 1e-8 m² area + 2 crossing lines", &row_cp);

    // Row (d): clockwise points (area = -0.25 m²) + 0 lines, + 1 disjoint line, + 2 crossing lines.
    // Also verify grading::apply::check keeps "the outline turns inside out" as its first message.
    for (tag, extra_lines) in [
        ("(d0) clockwise outline + 0 lines", vec![]),
        (
            "(d1) clockwise outline + 1 disjoint line",
            vec![line("l1", &[(0.10, 0.25), (0.40, 0.25)], false)],
        ),
        (
            "(d2) clockwise outline + 2 crossing lines",
            vec![
                line("l1", &[(0.10, 0.25), (0.40, 0.25)], false),
                line("l2", &[(0.25, 0.10), (0.25, 0.40)], false),
            ],
        ),
    ] {
        let mut p = rect_poly(0.5, 0.5, MeshingSettings::default());
        p.points.reverse();
        p.lines = extra_lines;
        assert_all_err(tag, &p);
        assert_eq!(
            apply::check(&p).unwrap_err(),
            "the outline turns inside out",
            "{tag}: grading::apply::check must keep 'the outline turns inside out' first"
        );
    }

    // Extra parity: invalid subdivisions (> 4) and invalid curves fail grading::apply::check too.
    let mut bad_sub = rect_poly(0.5, 0.5, MeshingSettings::default());
    bad_sub.subdivisions = 5;
    assert!(bad_sub.validate_geometry().is_err());
    assert!(apply::check(&bad_sub).is_err());
    assert!(bad_sub.build(&mat).is_err());

    // Extra parity: curved outline whose flattened samples exceed 4,096 (contour subdivision
    // budget) fails validate_geometry, grading::apply::check, and build identically.
    let mut over_4096 = PolygonPattern {
        points: (0..4096)
            .map(|i| {
                let theta = std::f64::consts::TAU * (i as f64) / 4096.0;
                DVec2::new(2.0 + theta.cos(), 2.0 + theta.sin())
            })
            .collect(),
        edges: (0..4096).map(|i| format!("e{i}")).collect(),
        subdivisions: 0,
        meshing: Some(MeshingSettings::default()),
        curves: BTreeMap::new(),
        holes: vec![],
        lines: vec![],
        target_lengths: BTreeMap::new(),
        seam_allowances: BTreeMap::new(),
        notches: BTreeMap::new(),
        corner_treatments: BTreeMap::new(),
    };
    // Bow one edge slightly so flattening produces >= 2 chords, pushing total samples to > 4096.
    let mid = over_4096.points[0].lerp(over_4096.points[1], 0.5) + DVec2::new(0.01, 0.01);
    over_4096.curves.insert("e0".into(), [mid, mid]);
    assert!(over_4096.validate_geometry().is_err());
    assert!(apply::check(&over_4096).is_err());
    assert!(over_4096.build(&mat).is_err());
}

#[test]
fn grading_subnormal_squared_tangent_normalizes_without_nan_or_misdispatch() {
    // Reproducer from independent review (Medium 1): curved-armhole panel graded M -> L with
    // tangent (-1e-200, 0.0) at outer corner (0.40, 0.50), pointing strictly along straight
    // "shoulder". `(-1e-200)^2` underflows to 0.0 in f64; safe scaled normalization must stay
    // finite and match the edge-frame transform scaled by 1e-198 from (-1e-2, 0.0).
    let make_panel = |t_corner: DVec2, t_mid_curve: DVec2| {
        let mut poly = PolygonPattern {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(0.40, 0.0),
                DVec2::new(0.40, 0.50),
                DVec2::new(0.0, 0.50),
            ],
            edges: vec![
                "hem".into(),
                "armhole".into(),
                "shoulder".into(),
                "center".into(),
            ],
            subdivisions: 0,
            meshing: Some(MeshingSettings {
                target_edge_m: 0.04,
                ..Default::default()
            }),
            curves: BTreeMap::from([(
                "armhole".into(),
                [DVec2::new(0.40, 0.16), DVec2::new(0.32, 0.34)],
            )]),
            holes: vec![],
            lines: vec![],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        poly.lines.push(InternalLine {
            id: "corner_line".into(),
            points: vec![DVec2::new(0.40, 0.50), DVec2::new(0.15, 0.35)],
            tangents: vec![t_corner, DVec2::ZERO],
            closed: false,
            group: None,
        });
        // Also place a line starting on curved "armhole" heading into the interior with a tiny
        // tangent aligned with the armhole tangent so `transform_on_outer_edge`'s alignment check
        // exercises `safe_unit_vec` without underflow.
        let arm = poly.edge_points(1).unwrap();
        let p_a = curves::arclength_point(&arm, 0.5);
        poly.lines.push(InternalLine {
            id: "arm_sub".into(),
            points: vec![p_a, DVec2::new(0.15, 0.25)],
            tangents: vec![t_mid_curve, DVec2::ZERO],
            closed: false,
            group: None,
        });
        poly
    };

    let mut grading = Grading::new("Default", &["M", "L"], 0).unwrap();
    let group = grading.groups[0].clone();
    let size_l = group.sizes[1].id.clone();
    let mut rules = PanelRules::default();
    rules.points.insert(
        "shoulder".into(),
        Rule {
            deltas: BTreeMap::from([(size_l.clone(), DVec2::new(0.03, 0.04))]),
            step: None,
        },
    );
    rules.points.insert(
        "armhole".into(),
        Rule {
            deltas: BTreeMap::from([(size_l.clone(), DVec2::new(0.03, 0.0))]),
            step: None,
        },
    );
    rules.curves.insert(
        "armhole".into(),
        Rule {
            deltas: BTreeMap::from([(size_l.clone(), DVec2::new(-0.020, 0.012))]),
            step: None,
        },
    );
    grading.panels.insert("p0".into(), rules.clone());

    let scale_ratio = 1e-198_f64;
    let ref_poly = make_panel(DVec2::new(-1e-2, 0.0), DVec2::new(0.0, 1e-2));
    let tiny_poly = make_panel(
        DVec2::new(-1e-2 * scale_ratio, 0.0),
        DVec2::new(0.0, 1e-2 * scale_ratio),
    );

    let g_ref = grade_polygon(&ref_poly, Some(&rules), &group, &size_l).unwrap();
    let g_tiny = grade_polygon(&tiny_poly, Some(&rules), &group, &size_l).unwrap();
    assert!(g_ref.problem.is_none(), "{:?}", g_ref.problem);
    assert!(g_tiny.problem.is_none(), "{:?}", g_tiny.problem);

    let t_ref = g_ref.polygon.lines[0].tangents[0];
    let t_tiny = g_tiny.polygon.lines[0].tangents[0];
    assert!(t_tiny.is_finite(), "graded tiny tangent must stay finite");
    let rescaled = t_tiny / scale_ratio;
    let rel_err = (rescaled - t_ref).length() / t_ref.length();
    assert!(
        rel_err < 1e-12,
        "1e-200 corner tangent mis-dispatched: got {t_tiny:?}, expected {:?} (rel_err={rel_err:.3e})",
        t_ref * scale_ratio
    );

    let t_curve_ref = g_ref.polygon.lines[1].tangents[0];
    let t_curve_tiny = g_tiny.polygon.lines[1].tangents[0];
    assert!(
        t_curve_tiny.is_finite(),
        "graded tiny curved-edge tangent must stay finite"
    );
    let curve_rel_err =
        ((t_curve_tiny / scale_ratio) - t_curve_ref).length() / t_curve_ref.length();
    assert!(
        curve_rel_err < 1e-12,
        "1e-200 curved-edge tangent drifted: got {t_curve_tiny:?}, expected {:?} (rel_err={curve_rel_err:.3e})",
        t_curve_ref * scale_ratio
    );
}

/// Review Low 1: an outer contour with a `~1.1 µm`-leg `48.45°` V-notch (which built cleanly on
/// `71da698` and has `|u x v| < 1e-12 m²`) must be accepted across all four entry points and
/// mesh via the unmodified legacy path (bit-identical to `71da698` on Linux x86-64, and
/// bit-identical to `build_legacy_direct` on every platform), while genuine `180°` double-backs
/// remain rejected across all four entry points at both macro and micrometre scales.
#[test]
fn micro_v_notch_outline_builds_identically_and_real_double_backs_stay_rejected() {
    let mat = Material::default();
    let settings = MeshingSettings::default();
    let v_notch = PolygonPattern {
        points: vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.3, 0.0),
            DVec2::new(0.3, 0.3),
            DVec2::new(0.15000045, 0.3),
            DVec2::new(0.15, 0.2999990),
            DVec2::new(0.14999955, 0.3),
            DVec2::new(0.0, 0.3),
        ],
        edges: vec![
            "bottom".into(),
            "right".into(),
            "top_r".into(),
            "notch_r".into(),
            "notch_l".into(),
            "top_l".into(),
            "left".into(),
        ],
        subdivisions: 0,
        meshing: Some(settings.clone()),
        curves: BTreeMap::new(),
        holes: vec![],
        lines: vec![],
        target_lengths: BTreeMap::new(),
        seam_allowances: BTreeMap::new(),
        notches: BTreeMap::new(),
        corner_treatments: BTreeMap::new(),
    };

    let outer = v_notch
        .validate_geometry()
        .expect("validate_geometry must accept 1.1 µm-leg 48.45° V-notch");
    assert_eq!(outer.len(), 7);
    assert_eq!(
        apply::check(&v_notch),
        Ok(()),
        "grading::apply::check must accept 1.1 µm-leg 48.45° V-notch"
    );
    assert_eq!(
        v_notch.domain_validation_kind().unwrap(),
        "boundary_only",
        "V-notch without holes/lines must stay on boundary_only legacy path"
    );
    let built = v_notch
        .build(&mat)
        .expect("PolygonPattern::build must accept 1.1 µm-leg 48.45° V-notch");
    let direct = v_notch
        .build_legacy_direct(&mat)
        .expect("build_legacy_direct must accept 1.1 µm-leg 48.45° V-notch");
    assert!(built.junction_vertices.is_empty());
    let tri = meshing::triangulate_domain(&outer, &v_notch.edges, &[], &[], &settings)
        .expect("triangulate_domain must accept 1.1 µm-leg 48.45° V-notch");
    assert_eq!(tri.uv.len(), built.mesh.uv.len());

    // Every platform: bit-identical to direct legacy path in the same run.
    let uv_bits = |pts: &[DVec2]| -> Vec<(u64, u64)> {
        pts.iter().map(|p| (p.x.to_bits(), p.y.to_bits())).collect()
    };
    assert_eq!(uv_bits(&built.mesh.uv), uv_bits(&direct.mesh.uv));
    let tri_verts = |m: &fashioncraft::model::Mesh| -> Vec<[usize; 3]> {
        m.triangles.iter().map(|t| t.vertices).collect()
    };
    assert_eq!(tri_verts(&built.mesh), tri_verts(&direct.mesh));
    assert_eq!(built.boundaries, direct.boundaries);

    let template = single_panel_template(v_notch, 0.2);
    let compiled = template.compile().unwrap();
    assert_eq!(compiled.mesh.uv.len(), built.mesh.uv.len());
    assert_eq!(compiled.mesh.triangles.len(), built.mesh.triangles.len());

    // Genuine 180° double-backs must stay rejected across all four entry points (macro,
    // rotated 2 µm micro scale, and open internal line).
    let macro_fold = PolygonPattern {
        points: vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.3, 0.0),
            DVec2::new(0.3, 0.3),
            DVec2::new(0.15, 0.3),
            DVec2::new(0.15, 0.25),
            DVec2::new(0.15, 0.28),
            DVec2::new(0.0, 0.3),
        ],
        edges: vec![
            "bottom".into(),
            "right".into(),
            "top_a".into(),
            "spike_down".into(),
            "spike_up".into(),
            "top_b".into(),
            "left".into(),
        ],
        ..rect_poly(0.3, 0.3, settings.clone())
    };
    for err in [
        macro_fold.validate_geometry().unwrap_err(),
        apply::check(&macro_fold).unwrap_err(),
        macro_fold
            .build(&mat)
            .err()
            .expect("build must reject macro fold"),
    ] {
        assert!(
            err.contains("double back") || err.contains("Self-intersecting"),
            "expected double-back or self-intersection error for macro outline fold, got: {err}"
        );
    }
    let tri_fold_err =
        meshing::triangulate_domain(&macro_fold.points, &macro_fold.edges, &[], &[], &settings)
            .err()
            .expect("triangulate_domain must reject macro fold");
    assert!(
        tri_fold_err.contains("double back") || tri_fold_err.contains("Self-intersecting"),
        "expected double-back or self-intersection error from triangulate_domain for macro outline fold, got: {tri_fold_err}"
    );

    let mut macro_line_poly = rect_poly(0.3, 0.3, settings.clone());
    macro_line_poly.lines.push(line(
        "macro_fold",
        &[(0.05, 0.15), (0.20, 0.15), (0.10, 0.15)],
        false,
    ));
    let outer_rect = macro_line_poly.outer_points().unwrap();
    for err in [
        macro_line_poly.validate_geometry().unwrap_err(),
        apply::check(&macro_line_poly).unwrap_err(),
        macro_line_poly
            .build(&mat)
            .err()
            .expect("build must reject macro line fold"),
        meshing::triangulate_domain(
            &outer_rect,
            &macro_line_poly.edges,
            &[],
            &macro_line_poly.lines,
            &settings,
        )
        .err()
        .expect("triangulate_domain must reject macro line fold"),
    ] {
        assert!(
            err.contains("double back"),
            "expected double-back error for macro line fold, got: {err}"
        );
    }

    let theta = 37.0_f64.to_radians();
    let dir = DVec2::new(theta.cos(), theta.sin());
    let mut micro_line_poly = rect_poly(0.3, 0.3, settings.clone());
    let p0 = DVec2::new(0.15, 0.15);
    let p1 = p0 + dir * 2e-6;
    let p2 = p0 + dir * 0.5e-6;
    micro_line_poly.lines.push(InternalLine {
        id: "micro_fold".into(),
        points: vec![p0, p1, p2],
        tangents: vec![DVec2::ZERO; 3],
        closed: false,
        group: None,
    });
    for err in [
        micro_line_poly.validate_geometry().unwrap_err(),
        apply::check(&micro_line_poly).unwrap_err(),
        micro_line_poly
            .build(&mat)
            .err()
            .expect("build must reject micro fold"),
        meshing::triangulate_domain(
            &outer_rect,
            &micro_line_poly.edges,
            &[],
            &micro_line_poly.lines,
            &settings,
        )
        .err()
        .expect("triangulate_domain must reject micro fold"),
    ] {
        assert!(
            err.contains("double back"),
            "expected double-back error for rotated 2 µm line fold, got: {err}"
        );
    }
}

/// Review Low 2: in non-base graded sizes, `10 µm` boundary pinning skips strictly disjoint
/// base anchors (`1e-12 < d <= 10 µm`) whenever pinning would create a new junction below the
/// `2.0°` material / `1.0°` metric floor (letting that anchor grade via `field.map` as on
/// `71da698`), while keeping `10 µm` pinning active for `>= 2.0°` / `>= 1.0°` angles and for
/// anchors already at `0.0 m` on the base boundary.
#[test]
fn grading_skips_pinning_near_outline_anchor_that_would_violate_angle_floor() {
    let build_size_l_rules = |size_l: &str| {
        let mut rules = PanelRules::default();
        for edge in ["right", "top"] {
            rules.points.insert(
                edge.into(),
                Rule {
                    deltas: BTreeMap::from([(size_l.to_string(), DVec2::new(0.02, 0.0))]),
                    step: None,
                },
            );
        }
        rules
    };

    let grading_base = Grading::new("Default", &["M", "L"], 0).unwrap();
    let group = grading_base.groups[0].clone();
    let size_l = group.sizes[1].id.clone();

    // Case 1: Exact review reproducer — `[0, 0.5]²` (`target_edge_m = 0.05`) with
    // `l1 = (0.10, 5e-6) -> +0.15 @ 1.5°` (5 µm from `"bottom"`), graded M -> L.
    {
        let mut poly = rect_poly(
            0.5,
            0.5,
            MeshingSettings {
                target_edge_m: 0.05,
                ..Default::default()
            },
        );
        let ang = 1.5_f64.to_radians();
        let p0 = DVec2::new(0.10, 5e-6);
        let p1 = p0 + DVec2::new(0.15 * ang.cos(), 0.15 * ang.sin());
        poly.lines.push(InternalLine {
            id: "l1".into(),
            points: vec![p0, p1],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        });

        let mut tmpl = single_panel_template(poly.clone(), 0.2);
        let mut grading = grading_base.clone();
        grading
            .panels
            .insert("p0".into(), build_size_l_rules(&size_l));
        tmpl.grading = Some(grading);

        let base_compiled = tmpl.compile().expect("base size compiles");
        assert!(!base_compiled.mesh.uv.is_empty());

        let graded_panel = grade_polygon(
            &poly,
            tmpl.grading.as_ref().unwrap().panels.get("p0"),
            &group,
            &size_l,
        )
        .unwrap();
        assert!(
            graded_panel.problem.is_none(),
            "Low 2 reproducer must grade with problem = None, got {:?}",
            graded_panel.problem
        );
        // Anchor must have stayed off y = 0 (graded via field.map as on 71da698).
        assert!(
            graded_panel.polygon.lines[0].points[0].y > 1e-6,
            "near-outline 1.5° anchor must skip pinning and keep ~5 µm offset, got {:?}",
            graded_panel.polygon.lines[0].points[0]
        );
        assert_eq!(
            graded_panel.polygon.domain_validation_kind().unwrap(),
            "legacy_disjoint_with_fallback"
        );
        let size_l_tmpl =
            template_in_size(&tmpl, &group.id, &size_l).expect("template_in_size must succeed");
        let compiled_l = size_l_tmpl.compile().expect("graded size L must compile");
        assert!(!compiled_l.mesh.uv.is_empty());
    }

    // Case 2: Anisotropic metric `< 1.0°` floor (`anisotropy = 3.5, axis_degrees = 90.0`,
    // `2.5°` material -> `0.71°` metric at `5 µm` from `"bottom"`) — pinning skipped, grades clean.
    {
        let mut poly = rect_poly(
            0.5,
            0.5,
            MeshingSettings {
                target_edge_m: 0.05,
                anisotropy: 3.5,
                axis_degrees: 90.0,
                ..Default::default()
            },
        );
        let ang = 2.5_f64.to_radians();
        let p0 = DVec2::new(0.10, 5e-6);
        let p1 = p0 + DVec2::new(0.15 * ang.cos(), 0.15 * ang.sin());
        poly.lines.push(InternalLine {
            id: "l_metric".into(),
            points: vec![p0, p1],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        });
        let rules = build_size_l_rules(&size_l);
        let graded = grade_polygon(&poly, Some(&rules), &group, &size_l).unwrap();
        assert!(
            graded.problem.is_none(),
            "anisotropic < 1.0° metric near-outline line must skip pinning, got {:?}",
            graded.problem
        );
        assert!(graded.polygon.lines[0].points[0].y > 1e-6);
    }

    // Case 3: Contrast — a `5 µm` near-outline line at `10.0°` (well above both floors) MUST
    // still be pinned onto `y = 0.0 m`, and an already-zero-gap (`0.0 m`) line at `2.02°` that
    // grades below `2.0°` MUST stay pinned and report the angle-floor problem honestly.
    {
        let mut poly = rect_poly(
            0.5,
            0.5,
            MeshingSettings {
                target_edge_m: 0.05,
                ..Default::default()
            },
        );
        let ang_ok = 10.0_f64.to_radians();
        let p0_ok = DVec2::new(0.10, 5e-6);
        let p1_ok = p0_ok + DVec2::new(0.15 * ang_ok.cos(), 0.15 * ang_ok.sin());
        poly.lines.push(InternalLine {
            id: "l_10deg".into(),
            points: vec![p0_ok, p1_ok],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        });
        let rules = build_size_l_rules(&size_l);
        let graded_ok = grade_polygon(&poly, Some(&rules), &group, &size_l).unwrap();
        assert!(graded_ok.problem.is_none(), "{:?}", graded_ok.problem);
        assert!(
            graded_ok.polygon.lines[0].points[0].y.abs() < 1e-12,
            "10° near-outline line must still be pinned to y = 0, got {:?}",
            graded_ok.polygon.lines[0].points[0]
        );

        let mut poly_zero = rect_poly(
            0.5,
            0.5,
            MeshingSettings {
                target_edge_m: 0.05,
                ..Default::default()
            },
        );
        let ang_zero = 2.02_f64.to_radians();
        let p0_z = DVec2::new(0.10, 0.0);
        let p1_z = p0_z + DVec2::new(0.15 * ang_zero.cos(), 0.15 * ang_zero.sin());
        poly_zero.lines.push(InternalLine {
            id: "l_zero".into(),
            points: vec![p0_z, p1_z],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        });
        let graded_zero = grade_polygon(&poly_zero, Some(&rules), &group, &size_l).unwrap();
        assert!(
            graded_zero.polygon.lines[0].points[0].y.abs() < 1e-12,
            "already-zero-gap base anchor must remain pinned to y = 0"
        );
        assert!(
            graded_zero
                .problem
                .as_deref()
                .is_some_and(|p| p.contains("minimum 2.0°")),
            "already-zero-gap line grading below 2.0° must still report the floor, got {:?}",
            graded_zero.problem
        );
    }
}

/// Review Medium 2: a `2 µm`-leg `179.99999°` micro double-back must be rejected across all four
/// entry points (`validate_geometry`, `grading::apply::check`, `triangulate_domain`, `build`),
/// maintaining 4-way parity while the `1.1 µm`-leg `48.45°` V-notch stays accepted.
#[test]
fn micro_double_back_rejected_in_four_way_parity() {
    let mat = Material::default();
    let settings = MeshingSettings::default();
    let mut poly = rect_poly(0.3, 0.3, settings.clone());
    let turn = (1e-5_f64).to_radians();
    let p0 = DVec2::new(0.15, 0.15);
    let p1 = DVec2::new(0.150002, 0.15);
    let p2 = p1 + 2e-6 * DVec2::new(-turn.cos(), turn.sin());
    poly.lines.push(InternalLine {
        id: "micro_fold".into(),
        points: vec![p0, p1, p2],
        tangents: vec![DVec2::ZERO; 3],
        closed: false,
        group: None,
    });

    let outer = poly.outer_points().unwrap();
    let r_val = poly.validate_geometry();
    let r_chk = apply::check(&poly);
    let r_tri =
        meshing::triangulate_domain(&outer, &poly.edges, &poly.holes, &poly.lines, &settings);
    let r_bld = poly.build(&mat);

    for (label, res) in [
        ("validate_geometry", r_val.map(|_| ())),
        ("grading::apply::check", r_chk),
        ("triangulate_domain", r_tri.map(|_| ())),
        ("PolygonPattern::build", r_bld.map(|_| ())),
    ] {
        let err = res.expect_err(&format!(
            "{label} must reject 2 µm-leg 179.99999° micro double-back"
        ));
        assert!(
            err.contains("double back"),
            "{label}: expected double-back error, got: {err}"
        );
    }
}

/// Review Low 1: when two strictly disjoint near-outline lines (`<= 10 µm` from the outline)
/// would pin onto the same boundary point and form an acute `< 2.0°` junction with each other,
/// grading must skip pinning them so they grade via `field.map` and compile cleanly as on 71da698.
#[test]
fn grading_skips_pinning_when_two_near_outline_lines_would_form_acute_junction() {
    let grading_base = Grading::new("Default", &["M", "L"], 0).unwrap();
    let group = grading_base.groups[0].clone();
    let size_l = group.sizes[1].id.clone();

    let mut rules = PanelRules::default();
    for edge in ["right", "top"] {
        rules.points.insert(
            edge.into(),
            Rule {
                deltas: BTreeMap::from([(size_l.clone(), DVec2::new(0.02, 0.0))]),
                step: None,
            },
        );
    }

    // Reproducer: l1 at (0.10, 5e-6) @ 10.0° and l2 at (0.10, 9e-6) @ 11.0° (1° apart).
    {
        let mut poly = rect_poly(
            0.5,
            0.5,
            MeshingSettings {
                target_edge_m: 0.05,
                ..Default::default()
            },
        );
        let a1 = 10.0_f64.to_radians();
        let a2 = 11.0_f64.to_radians();
        let p1 = DVec2::new(0.10, 5e-6);
        let p2 = DVec2::new(0.10, 9e-6);
        poly.lines.push(line(
            "l1",
            &[
                (p1.x, p1.y),
                (p1.x + 0.15 * a1.cos(), p1.y + 0.15 * a1.sin()),
            ],
            false,
        ));
        poly.lines.push(line(
            "l2",
            &[
                (p2.x, p2.y),
                (p2.x + 0.15 * a2.cos(), p2.y + 0.15 * a2.sin()),
            ],
            false,
        ));

        let mut tmpl = single_panel_template(poly.clone(), 0.2);
        let mut grading = grading_base.clone();
        grading.panels.insert("p0".into(), rules.clone());
        tmpl.grading = Some(grading);

        tmpl.compile().expect("base size compiles");
        let graded = grade_polygon(&poly, Some(&rules), &group, &size_l).unwrap();
        assert!(
            graded.problem.is_none(),
            "two near-outline lines (10° and 11°) must skip pinning and grade cleanly, got {:?}",
            graded.problem
        );
        assert!(
            graded.polygon.lines[0].points[0].y > 1e-6
                && graded.polygon.lines[1].points[0].y > 1e-6,
            "both near-outline anchors must remain off y = 0, got {:?} and {:?}",
            graded.polygon.lines[0].points[0],
            graded.polygon.lines[1].points[0]
        );
        let size_l_tmpl = template_in_size(&tmpl, &group.id, &size_l).unwrap();
        size_l_tmpl
            .compile()
            .expect("graded size L must compile cleanly");
    }

    // Contrast: l1 at (0.10, 5e-6) @ 10.0° and l2 at (0.10, 9e-6) @ 45.0° (35° apart) stay pinned.
    {
        let mut poly = rect_poly(
            0.5,
            0.5,
            MeshingSettings {
                target_edge_m: 0.05,
                ..Default::default()
            },
        );
        let a1 = 10.0_f64.to_radians();
        let a2 = 45.0_f64.to_radians();
        let p1 = DVec2::new(0.10, 5e-6);
        let p2 = DVec2::new(0.10, 9e-6);
        poly.lines.push(line(
            "l1",
            &[
                (p1.x, p1.y),
                (p1.x + 0.15 * a1.cos(), p1.y + 0.15 * a1.sin()),
            ],
            false,
        ));
        poly.lines.push(line(
            "l2",
            &[
                (p2.x, p2.y),
                (p2.x + 0.15 * a2.cos(), p2.y + 0.15 * a2.sin()),
            ],
            false,
        ));
        let graded = grade_polygon(&poly, Some(&rules), &group, &size_l).unwrap();
        assert!(graded.problem.is_none(), "{:?}", graded.problem);
        assert!(
            graded.polygon.lines[0].points[0].y.abs() < 1e-12
                && graded.polygon.lines[1].points[0].y.abs() < 1e-12,
            "well-separated near-outline lines (35° apart) must stay pinned to y = 0"
        );
    }
}

/// Mac defect 2: a `LegacyDisjointWithFallback` panel whose legacy mesh has a triangle between
/// `1e-14` and `5e-13 m²` (refused by OGC as `"OGC degenerate initial face"`) must route to the
/// arrangement fallback so `VbdSolver::new` and a VBD step succeed; every arrangement mesh must
/// also satisfy OGC's initial-face predicate when placed flat.
#[test]
fn legacy_ogc_degenerate_face_routes_to_arrangement_and_arrangement_meshes_pass_ogc() {
    let assert_ogc_valid_flat = |label: &str, compiled: &CompiledGarment| {
        let x: Vec<DVec3> = compiled.mesh.uv.iter().map(|p| p.extend(0.0)).collect();
        let tris: Vec<[usize; 3]> = compiled.mesh.triangles.iter().map(|t| t.vertices).collect();
        for (i, &[a, b, c]) in tris.iter().enumerate() {
            let cross_sq = (x[b] - x[a]).cross(x[c] - x[a]).length_squared();
            assert!(
                cross_sq >= 1e-24,
                "{label}: triangle {i} fails OGC initial-face check (|cross|^2 = {cross_sq:.3e} < 1e-24)"
            );
        }
        OgcWorld::new(&x, tris, x.len(), std::iter::empty::<[usize; 2]>())
            .unwrap_or_else(|e| panic!("{label}: OgcWorld::new failed on flat mesh: {e}"));
    };

    // Part A: `1.2 µm` panel whose legacy mesh compiles (> 1e-14 m²) yet fails OGC: under the
    // panel-level OGC fallback rule, `build` and unsewn `compile` rescue it via the arrangement
    // (0 OGC-refused faces, `VbdSolver::new` + `step` succeed), just like `50 nm @ 90°` where
    // legacy meshing itself fails (`<= 1e-14 m²`).
    let settings = MeshingSettings {
        target_edge_m: 0.025,
        ..Default::default()
    };
    let mut poly = rect_poly(0.2, 0.2, settings.clone());
    poly.lines.push(line(
        "l1",
        &[(0.05, 0.10), (0.10, 0.10), (0.1000012, 0.10), (0.15, 0.10)],
        false,
    ));
    poly.lines
        .push(line("l2", &[(0.10, 0.1000005), (0.10, 0.15)], false));

    assert_eq!(
        poly.domain_validation_kind().unwrap(),
        "legacy_disjoint_with_fallback"
    );
    let mat = Material::default();
    let legacy = poly
        .build_legacy_direct(&mat)
        .expect("direct legacy mesh must compile (> 1e-14 m²)");
    let legacy_min_area = legacy
        .mesh
        .triangles
        .iter()
        .map(|t| t.area)
        .fold(f64::INFINITY, f64::min);
    assert!(
        legacy_min_area > 1e-14 && legacy_min_area < 5e-13,
        "reproducer precondition: legacy min triangle area must lie in (1e-14, 5e-13) m², got {legacy_min_area:.3e}"
    );
    let built_12 = poly.build(&mat).unwrap();
    assert!(
        !built_12.junction_vertices.is_empty(),
        "1.2 µm OGC-refused panel must rescue via arrangement at panel level"
    );
    let compiled_12 = single_panel_template(poly, 0.2)
        .compile()
        .expect("unsewn 1.2 µm panel must compile via arrangement rescue");
    assert_ogc_valid_flat("mac2_1_2um_rescue", &compiled_12);
    {
        let mut state_12 = compiled_12.initial_state.clone();
        let mut solver_12 = VbdSolver::new(std::sync::Arc::new(compiled_12), None, &state_12)
            .expect("VbdSolver::new must accept rescued 1.2 µm panel");
        solver_12
            .step(
                &mut state_12,
                &VbdSettings {
                    dt: 1.0 / 240.0,
                    iterations: 2,
                    ..Default::default()
                },
                None,
            )
            .expect("short VBD step on rescued 1.2 µm panel must succeed");
        assert!(state_12.x.iter().all(|p| p.is_finite()));
    }

    let mut sliver_ortho = rect_poly(
        0.6,
        0.5,
        MeshingSettings {
            target_edge_m: 0.05,
            ..Default::default()
        },
    );
    sliver_ortho
        .lines
        .push(line("l1", &[(0.10, 0.25), (0.40, 0.25)], false));
    sliver_ortho
        .lines
        .push(line("l2", &[(0.35, 0.25 - 5e-8), (0.35, 0.10)], false));
    assert!(sliver_ortho.build_legacy_direct(&mat).is_err());

    let tmpl = single_panel_template(sliver_ortho, 0.2);
    let compiled = tmpl
        .compile()
        .expect("50 nm @ 90° panel whose legacy build fails must compile via arrangement fallback");
    assert_ogc_valid_flat("sliver_ortho_fallback", &compiled);

    let mut state = compiled.initial_state.clone();
    let mut solver = VbdSolver::new(std::sync::Arc::new(compiled), None, &state)
        .expect("VbdSolver::new must succeed after routing legacy-failing sliver to arrangement");
    let vbd_settings = VbdSettings {
        dt: 1.0 / 240.0,
        iterations: 2,
        ..Default::default()
    };
    solver
        .step(&mut state, &vbd_settings, None)
        .expect("short VBD step must succeed");
    assert!(state.x.iter().all(|p| p.is_finite()));

    // Part B: Sweep representative arrangement meshes and assert every triangle passes OGC flat.
    let mut cases: Vec<(&str, PolygonPattern)> = Vec::new();

    // 1. Orthogonal + diagonal crossing + T-junctions.
    let mut cross = rect_poly(0.4, 0.4, settings.clone());
    cross
        .lines
        .push(line("h", &[(0.0, 0.2), (0.4, 0.2)], false));
    cross
        .lines
        .push(line("v", &[(0.2, 0.0), (0.2, 0.4)], false));
    cross
        .lines
        .push(line("d", &[(0.05, 0.05), (0.35, 0.35)], false));
    cases.push(("arr_cross_tjunc", cross));

    // 2. Shallow 2.05° crossing near floor.
    let mut shallow = rect_poly(0.4, 0.4, settings.clone());
    let rad = 2.05_f64.to_radians();
    shallow
        .lines
        .push(line("base", &[(0.05, 0.2), (0.35, 0.2)], false));
    shallow.lines.push(line(
        "shallow",
        &[
            (0.2 - 0.1 * rad.cos(), 0.2 - 0.1 * rad.sin()),
            (0.2 + 0.1 * rad.cos(), 0.2 + 0.1 * rad.sin()),
        ],
        false,
    ));
    cases.push(("arr_shallow_2_05deg", shallow));

    // 3. Adjacent edge-sharing closed shapes + hole rim touch.
    let mut shapes = rect_poly(0.4, 0.4, settings.clone());
    shapes.holes.push(Hole {
        points: vec![
            DVec2::new(0.28, 0.28),
            DVec2::new(0.28, 0.34),
            DVec2::new(0.34, 0.34),
            DVec2::new(0.34, 0.28),
        ],
        edges: vec!["h0".into(), "h1".into(), "h2".into(), "h3".into()],
    });
    shapes.lines.push(line(
        "sq1",
        &[(0.0, 0.0), (0.15, 0.0), (0.15, 0.15), (0.0, 0.15)],
        true,
    ));
    shapes.lines.push(line(
        "sq2",
        &[(0.15, 0.0), (0.30, 0.0), (0.30, 0.15), (0.15, 0.15)],
        true,
    ));
    shapes
        .lines
        .push(line("to_hole", &[(0.31, 0.15), (0.31, 0.28)], false));
    cases.push(("arr_shapes_and_hole_touch", shapes));

    // 4. 10x10 orthogonal quilting lattice.
    let mut quilt = rect_poly(0.4, 0.4, settings.clone());
    for i in 1..=10 {
        let p = 0.4 * (i as f64) / 11.0;
        quilt
            .lines
            .push(line(&format!("qh_{i}"), &[(0.0, p), (0.4, p)], false));
        quilt
            .lines
            .push(line(&format!("qv_{i}"), &[(p, 0.0), (p, 0.4)], false));
    }
    cases.push(("arr_quilt_10x10", quilt));

    // 5. Collinear overlapping + sub-tolerance near-miss snap.
    let mut snap = rect_poly(0.4, 0.4, settings);
    snap.lines
        .push(line("c1", &[(0.05, 0.2), (0.25, 0.2)], false));
    snap.lines
        .push(line("c2", &[(0.15, 0.2), (0.35, 0.2)], false));
    snap.lines
        .push(line("near", &[(0.20, 0.2 + 5e-6), (0.20, 0.35)], false));
    cases.push(("arr_collinear_and_snap", snap));

    for (label, poly) in cases {
        let compiled = single_panel_template(poly, 0.2)
            .compile()
            .unwrap_or_else(|e| panic!("{label}: compile failed: {e}"));
        assert_ogc_valid_flat(label, &compiled);
    }
}

/// Owner decision (b5e): on `LegacyDisjointWithFallback`, if the legacy mesh compiles
/// (`area > 1e-14`) and OGC refuses it, panel-level build uses the arrangement if it succeeds and
/// keeps the legacy mesh if the arrangement fails (keeping `0.4 µm @ 0.5°` bit-identical to
/// `71da698`); at garment level, if a `!allow_ease` seam fails after an OGC-refused panel switched
/// to arrangement, `GarmentTemplate::compile()` retries once with legacy meshes for all such
/// panels. Only when legacy meshing itself fails (`Err` or `area <= 1e-14`) does the arrangement
/// (or its error) take over unconditionally.
#[test]
fn legacy_ogc_refused_fallback_preserves_boundaries_and_non_ease_seams() {
    let mat = Material::default();

    // 1. `0.4 µm @ 0.5°`: legacy builds (`area > 1e-14`), OGC refuses, arrangement rejects `< 2°`
    // -> must return the exact legacy mesh (same as `build_legacy_direct`), and all four entry
    // points must agree (`Ok`).
    let mut near_04 = rect_poly(
        0.5,
        0.5,
        MeshingSettings {
            target_edge_m: 0.05,
            ..Default::default()
        },
    );
    near_04
        .lines
        .push(line("base_line", &[(0.10, 0.25), (0.40, 0.25)], false));
    let rad05 = 0.5_f64.to_radians();
    let s2 = DVec2::new(0.20, 0.25 + 4e-7);
    let e2 = s2 + DVec2::new(rad05.cos(), rad05.sin()) * 0.15;
    near_04
        .lines
        .push(line("near_acute", &[(s2.x, s2.y), (e2.x, e2.y)], false));

    let outer_04 = near_04.outer_points().unwrap();
    near_04
        .validate_geometry()
        .expect("0.4 µm @ 0.5° must pass validate_geometry");
    apply::check(&near_04).expect("0.4 µm @ 0.5° must pass grading::apply::check");
    let tri_04 = meshing::triangulate_domain(
        &outer_04,
        &near_04.edges,
        &near_04.holes,
        &near_04.lines,
        &near_04.meshing_settings(),
    )
    .expect("0.4 µm @ 0.5° must pass triangulate_domain via legacy mesh");
    let built_04 = near_04
        .build(&mat)
        .expect("0.4 µm @ 0.5° must build via legacy mesh");
    let direct_04 = near_04.build_legacy_direct(&mat).unwrap();
    assert_eq!(built_04.mesh.uv, direct_04.mesh.uv);
    assert_eq!(built_04.boundaries, direct_04.boundaries);
    assert_eq!(tri_04.uv, direct_04.mesh.uv);
    assert!(built_04.junction_vertices.is_empty());

    // 2. Review Check 3 item 2: `1.2 µm` panel paired with a `!allow_ease` seam matched to
    // pre-snap `l2` (`0.0499995 m`). Standalone `p0.build(&mat)` rescues via arrangement, while
    // `GarmentTemplate::compile()` retries once with legacy meshes for all OGC-refused panels so
    // the `!allow_ease` garment compiles identically to `71da698`.
    let settings = MeshingSettings {
        target_edge_m: 0.025,
        ..Default::default()
    };
    let mut p0 = rect_poly(0.2, 0.2, settings.clone());
    p0.lines.push(line(
        "l1",
        &[(0.05, 0.10), (0.10, 0.10), (0.1000012, 0.10), (0.15, 0.10)],
        false,
    ));
    p0.lines
        .push(line("l2", &[(0.10, 0.1000005), (0.10, 0.15)], false));
    let mut p1 = rect_poly(0.2, 0.2, settings);
    p1.lines
        .push(line("mate", &[(0.10, 0.1000005), (0.10, 0.15)], false));

    let mut tmpl = single_panel_template(p0.clone(), 0.2);
    let mut p1_panel = tmpl.panels[0].clone();
    p1_panel.id = "p1".into();
    p1_panel.name = "p1".into();
    p1_panel.polygon = Some(p1);
    p1_panel.placement = Placement {
        translation: DVec3::new(0.5, 0.0, 0.0),
        rotation_degrees: DVec3::ZERO,
    };
    tmpl.panels.push(p1_panel);
    tmpl.seams.push(SeamSpec {
        id: "s_ease".into(),
        a: BoundaryRef {
            panel: "p0".into(),
            side: Side::Bottom,
            edge: Some("l2".into()),
            range: [0.0, 1.0],
            reversed: false,
        },
        a_tail: vec![],
        b: BoundaryRef {
            panel: "p1".into(),
            side: Side::Bottom,
            edge: Some("mate".into()),
            range: [0.0, 1.0],
            reversed: false,
        },
        b_tail: vec![],
        reverse_b: false,
        stiffness: 50_000.0,
        allow_ease: false,
        notches: vec![],
    });
    let compiled = tmpl
        .compile()
        .expect("1.2 µm panel with !allow_ease seam matched to pre-snap l2 must compile");
    assert_eq!(compiled.seams.len(), 1);
    assert!(
        (compiled.seams[0].lengths[0] - 0.049_999_5).abs() < 1e-12,
        "seam length must match pre-snap l2 (0.0499995 m), got {}",
        compiled.seams[0].lengths[0]
    );
    let direct_p0 = p0.build_legacy_direct(&mat).unwrap();
    let p0_range = &compiled.panels[0];
    assert_eq!(
        &compiled.mesh.uv[p0_range.vertices.clone()],
        direct_p0.mesh.uv.as_slice(),
        "garment-level retry must restore legacy mesh for p0"
    );
    let built_p0 = p0.build(&mat).unwrap();
    assert!(
        !built_p0.junction_vertices.is_empty(),
        "standalone panel build rescues 1.2 µm via arrangement"
    );

    // 3. When legacy meshing itself fails (`area <= 1e-14`, e.g. `50 nm @ 90°`), the arrangement
    // takes over and passes `VbdSolver::new` + `step`; for `50 nm @ 0.5°`, the arrangement error
    // surfaces.
    let mut sliver_ortho = rect_poly(
        0.6,
        0.5,
        MeshingSettings {
            target_edge_m: 0.05,
            ..Default::default()
        },
    );
    sliver_ortho
        .lines
        .push(line("l1", &[(0.10, 0.25), (0.40, 0.25)], false));
    sliver_ortho
        .lines
        .push(line("l2", &[(0.35, 0.25 - 5e-8), (0.35, 0.10)], false));
    assert!(
        sliver_ortho.build_legacy_direct(&mat).is_err(),
        "50 nm @ 90° precondition: legacy build itself must fail with degenerate triangle"
    );
    let compiled_sliv = single_panel_template(sliver_ortho, 0.2)
        .compile()
        .expect("50 nm @ 90° must compile via arrangement fallback");
    let mut state = compiled_sliv.initial_state.clone();
    let mut solver = VbdSolver::new(std::sync::Arc::new(compiled_sliv), None, &state)
        .expect("50 nm @ 90° arrangement mesh must pass VbdSolver::new");
    solver
        .step(
            &mut state,
            &VbdSettings {
                dt: 1.0 / 240.0,
                iterations: 2,
                ..Default::default()
            },
            None,
        )
        .expect("50 nm @ 90° short VBD step must succeed");
}

/// Review Medium 1: exact 320-row double-back sweep (`2A_line_sym` 160 rows, `2B_line_asym` 100
/// rows, `2C_outer_v` 60 rows) comparing `PolygonPattern::build` against `build_legacy_direct`
/// (with `triangulate_domain == build` on all 320/320 rows and `validate_geometry ==
/// grading::apply::check` against `71da698`'s pre-triangulation predicate; as on `71da698`,
/// `validate_geometry` / `grading::apply::check` return `Ok` where `build` / `triangulate_domain`
/// fail during triangulation on the same `2B_line_asym` rows), plus preservation of the
/// `1.1 µm @ 48.45°` outer V-notch (both standalone and with crossing internal lines).
#[test]
fn double_back_320_row_sweep_matches_71da698_build_rule() {
    fn intersects_71da698(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
        let eps = 1e-12;
        if a.min(b).x > c.max(d).x + eps
            || c.min(d).x > a.max(b).x + eps
            || a.min(b).y > c.max(d).y + eps
            || c.min(d).y > a.max(b).y + eps
        {
            return false;
        }
        let cross = |p: DVec2, q: DVec2, r: DVec2| (q - p).perp_dot(r - p);
        cross(a, b, c) * cross(a, b, d) <= eps * eps && cross(c, d, a) * cross(c, d, b) <= eps * eps
    }

    fn outer_valid_71da698(pts: &[DVec2]) -> bool {
        let n = pts.len();
        if n < 3 || pts.iter().any(|p| !p.is_finite()) {
            return false;
        }
        let mut area = 0.0;
        for i in 0..n {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            area += a.perp_dot(b) * 0.5;
            if a.distance(b) < 1e-6 {
                return false;
            }
            for j in i + 1..n {
                if j == i + 1 || (i == 0 && j == n - 1) {
                    continue;
                }
                if intersects_71da698(a, b, pts[j], pts[(j + 1) % n]) {
                    return false;
                }
            }
        }
        area > 1e-8
    }

    fn open_line_simple_71da698(pts: &[DVec2]) -> bool {
        if pts.len() < 2 || pts.iter().any(|p| !p.is_finite()) {
            return false;
        }
        let segs: Vec<[DVec2; 2]> = pts.windows(2).map(|w| [w[0], w[1]]).collect();
        for (i, [a, b]) in segs.iter().copied().enumerate() {
            if a.distance(b) < 1e-6 {
                return false;
            }
            if i + 1 < segs.len() {
                let d = segs[i + 1][1];
                if (b - a).perp_dot(d - b).abs() < 1e-12 && (b - a).dot(d - b) < 0.0 {
                    return false;
                }
            }
            for (j, [c, d]) in segs.iter().copied().enumerate().skip(i + 1) {
                if j == i + 1 {
                    continue;
                }
                if intersects_71da698(a, b, c, d) {
                    return false;
                }
            }
        }
        true
    }

    let mat = Material::default();
    let settings = MeshingSettings {
        target_edge_m: 0.05,
        ..Default::default()
    };

    let angles_20 = [
        0.00001_f64,
        0.0001,
        0.001,
        0.005,
        0.01,
        0.02,
        0.03,
        0.05,
        0.1,
        0.3,
        0.32,
        0.5,
        1.0,
        2.0,
        5.0,
        15.0,
        48.45,
        90.0,
        150.0,
        179.9999,
    ];
    let mut total_rows = 0usize;
    let mut diffs = Vec::<String>::new();

    // 2A_line_sym: 8 leg lengths × 20 angles = 160 rows.
    let legs_2a = [
        0.5e-6, 0.9999e-6, 1.0e-6, 1.0001e-6, 1.1e-6, 2.0e-6, 3.0e-6, 5.0e-6,
    ];
    for &leg in &legs_2a {
        for &ang in &angles_20 {
            total_rows += 1;
            let rad = ang.to_radians();
            let p0 = DVec2::new(0.15, 0.15);
            let p1 = p0 + DVec2::new(leg, 0.0);
            let p2 = p1 + DVec2::new(-rad.cos(), rad.sin()) * leg;
            let mut poly = rect_poly(0.3, 0.3, settings.clone());
            poly.lines.push(line(
                "micro_fold",
                &[(p0.x, p0.y), (p1.x, p1.y), (p2.x, p2.y)],
                false,
            ));
            let expected_pre = open_line_simple_71da698(&[p0, p1, p2]);
            let expected_build = expected_pre && poly.build_legacy_direct(&mat).is_ok();
            let outer = poly.outer_points().unwrap();
            let r_val = poly.validate_geometry().is_ok();
            let r_chk = apply::check(&poly).is_ok();
            let r_tri = meshing::triangulate_domain(
                &outer,
                &poly.edges,
                &poly.holes,
                &poly.lines,
                &settings,
            )
            .is_ok();
            let r_bld = poly.build(&mat).is_ok();
            if r_val != expected_pre
                || r_chk != expected_pre
                || r_bld != expected_build
                || r_tri != r_bld
            {
                diffs.push(format!(
                    "2A leg={:.4}um ang={ang}deg: exp_pre={expected_pre} exp_bld={expected_build} got val={r_val} chk={r_chk} tri={r_tri} bld={r_bld}",
                    leg * 1e6
                ));
            }
        }
    }

    // 2B_line_asym: l1 = 0.10 m, 5 l2 lengths × 20 angles = 100 rows.
    let l1 = 0.10;
    let l2s_2b = [1.1e-6, 2.0e-6, 5.0e-6, 100.0e-6, 0.10];
    for &l2 in &l2s_2b {
        for &ang in &angles_20 {
            total_rows += 1;
            let rad = ang.to_radians();
            let p0 = DVec2::new(0.10, 0.15);
            let p1 = p0 + DVec2::new(l1, 0.0);
            let p2 = p1 + DVec2::new(-rad.cos(), rad.sin()) * l2;
            let mut poly = rect_poly(0.35, 0.35, settings.clone());
            poly.lines.push(line(
                "asym_fold",
                &[(p0.x, p0.y), (p1.x, p1.y), (p2.x, p2.y)],
                false,
            ));
            let expected_pre = open_line_simple_71da698(&[p0, p1, p2]);
            let expected_build = expected_pre && poly.build_legacy_direct(&mat).is_ok();
            let outer = poly.outer_points().unwrap();
            let r_val = poly.validate_geometry().is_ok();
            let r_chk = apply::check(&poly).is_ok();
            let r_tri = meshing::triangulate_domain(
                &outer,
                &poly.edges,
                &poly.holes,
                &poly.lines,
                &settings,
            )
            .is_ok();
            let r_bld = poly.build(&mat).is_ok();
            if r_val != expected_pre
                || r_chk != expected_pre
                || r_bld != expected_build
                || r_tri != r_bld
            {
                diffs.push(format!(
                    "2B l2={:.4}um ang={ang}deg: exp_pre={expected_pre} exp_bld={expected_build} got val={r_val} chk={r_chk} tri={r_tri} bld={r_bld}",
                    l2 * 1e6
                ));
            }
        }
    }

    // 2C_outer_v: inward V-indentation on `outer`, 4 leg lengths × 15 angles = 60 rows.
    let legs_2c = [1.0001e-6, 1.1e-6, 2.0e-6, 5.0e-6];
    let angles_15 = [
        0.00001_f64,
        0.0001,
        0.001,
        0.005,
        0.01,
        0.02,
        0.05,
        0.1,
        0.5,
        1.0,
        2.0,
        5.0,
        15.0,
        48.45,
        90.0,
    ];
    for &leg in &legs_2c {
        for &ang in &angles_15 {
            total_rows += 1;
            let half = (ang * 0.5).to_radians();
            let dx = leg * half.sin();
            let dy = leg * half.cos();
            let pts = vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(0.15 - dx, 0.0),
                DVec2::new(0.15, dy),
                DVec2::new(0.15 + dx, 0.0),
                DVec2::new(0.30, 0.0),
                DVec2::new(0.30, 0.30),
                DVec2::new(0.0, 0.30),
            ];
            let poly = PolygonPattern {
                points: pts.clone(),
                edges: vec![
                    "b0".into(),
                    "v0".into(),
                    "v1".into(),
                    "b1".into(),
                    "right".into(),
                    "top".into(),
                    "left".into(),
                ],
                ..rect_poly(0.3, 0.3, settings.clone())
            };
            let expected_pre = outer_valid_71da698(&pts);
            let expected_build = expected_pre && poly.build_legacy_direct(&mat).is_ok();
            let r_val = poly.validate_geometry().is_ok();
            let r_chk = apply::check(&poly).is_ok();
            let r_tri =
                meshing::triangulate_domain(&pts, &poly.edges, &poly.holes, &poly.lines, &settings)
                    .is_ok();
            let r_bld = poly.build(&mat).is_ok();
            if r_val != expected_pre
                || r_chk != expected_pre
                || r_bld != expected_build
                || r_tri != r_bld
            {
                diffs.push(format!(
                    "2C leg={:.4}um ang={ang}deg: exp_pre={expected_pre} exp_bld={expected_build} got val={r_val} chk={r_chk} tri={r_tri} bld={r_bld}",
                    leg * 1e6
                ));
            }
        }
    }

    assert_eq!(
        total_rows, 320,
        "sweep must cover exact 320 rows (160+100+60)"
    );
    assert!(
        diffs.is_empty(),
        "found {} difference(s) vs 71da698 build rule (first 10):\n{}",
        diffs.len(),
        diffs
            .iter()
            .take(10)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );

    // Confirm `1.1 µm @ 48.45°` outer V-notch stays accepted even when crossing lines route the
    // panel through `PlanarArrangement::build`.
    let half = (48.45_f64 * 0.5).to_radians();
    let dx = 1.1e-6 * half.sin();
    let dy = 1.1e-6 * half.cos();
    let mut v_with_cross = PolygonPattern {
        points: vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.15 - dx, 0.0),
            DVec2::new(0.15, dy),
            DVec2::new(0.15 + dx, 0.0),
            DVec2::new(0.30, 0.0),
            DVec2::new(0.30, 0.30),
            DVec2::new(0.0, 0.30),
        ],
        edges: vec![
            "b0".into(),
            "v0".into(),
            "v1".into(),
            "b1".into(),
            "right".into(),
            "top".into(),
            "left".into(),
        ],
        ..rect_poly(0.3, 0.3, settings.clone())
    };
    v_with_cross
        .lines
        .push(line("h", &[(0.05, 0.15), (0.25, 0.15)], false));
    v_with_cross
        .lines
        .push(line("v", &[(0.15, 0.05), (0.15, 0.25)], false));
    v_with_cross
        .validate_geometry()
        .expect("1.1 µm @ 48.45° outer V-notch with crossing lines must validate");
    v_with_cross
        .build(&mat)
        .expect("1.1 µm @ 48.45° outer V-notch with crossing lines must build");
}

/// Owner decision (b5d-cache): loose `.json` projects with a stale or unsigned fitting cache drop
/// `state` and `mesh_signature` at read time in `FittingProject::load_with_warnings()` with the
/// exact `.fcraft` warning, without modifying disk or weakening `FittingProject::compile()`;
/// matching states (including legacy-tag files) stay bit-identical; uncompilable templates do not
/// fail load or drop state; `HeadlessSession::open` surfaces the warning.
#[test]
fn json_stale_fitting_cache_dropped_at_load_matching_fcraft() {
    let dir = std::env::temp_dir().join(format!(
        "fashioncraft-b5d-cache-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let avatar_path = dir.join("box.obj");
    std::fs::write(
        &avatar_path,
        "v -0.15 0.95 -0.1\nv 0.15 0.95 -0.1\nv 0.15 1.45 -0.1\nv -0.15 1.45 -0.1\n\
         v -0.15 0.95 0.1\nv 0.15 0.95 0.1\nv 0.15 1.45 0.1\nv -0.15 1.45 0.1\n\
         f 1 3 2\nf 1 4 3\nf 5 6 7\nf 5 7 8\nf 1 2 6\nf 1 6 5\nf 4 8 7\nf 4 7 3\nf 1 5 8\nf 1 8 4\nf 2 3 7\nf 2 7 6\n",
    )
    .unwrap();

    let make_valid_project = || {
        let mut p = FittingProject::basic(GarmentKind::Tshirt, 0, avatar_path.clone());
        p.template = GarmentTemplate::two_panel_demo();
        let mut scene = p.compile().unwrap();
        for (k, x) in scene.state.x.iter_mut().enumerate() {
            x.y += (k as f64 * 0.17).sin() * 1e-4;
        }
        scene.state.time = 0.25;
        let sig = mesh_signature(&p.template, &scene.garment).unwrap();
        p.state = Some(scene.state);
        p.mesh_signature = Some(sig);
        p
    };

    // Helper: write a raw JSON project directly without recomputing `mesh_signature`.
    let write_raw_json = |path: &Path, project: &FittingProject| {
        std::fs::write(path, serde_json::to_string_pretty(project).unwrap()).unwrap();
    };

    let assert_state_bits_eq = |a: &fashioncraft::model::State, b: &fashioncraft::model::State| {
        assert_eq!(a.time.to_bits(), b.time.to_bits());
        assert_eq!(a.x.len(), b.x.len());
        assert_eq!(a.v.len(), b.v.len());
        for (pa, pb) in a.x.iter().zip(&b.x) {
            assert_eq!(
                pa.to_array().map(f64::to_bits),
                pb.to_array().map(f64::to_bits)
            );
        }
        for (va, vb) in a.v.iter().zip(&b.v) {
            assert_eq!(
                va.to_array().map(f64::to_bits),
                vb.to_array().map(f64::to_bits)
            );
        }
    };

    // 1. Matching state (current format) keeps `state` and `mesh_signature` bit-identical with no warning.
    let valid = make_valid_project();
    let valid_path = dir.join("valid.json");
    valid.save(&valid_path).unwrap();
    let (loaded_valid, warnings_valid) = FittingProject::load_with_warnings(&valid_path).unwrap();
    assert!(
        warnings_valid.is_empty(),
        "matching state must produce no warnings, got {warnings_valid:?}"
    );
    assert_state_bits_eq(
        loaded_valid.state.as_ref().unwrap(),
        valid.state.as_ref().unwrap(),
    );
    assert_eq!(loaded_valid.mesh_signature, valid.mesh_signature);

    // 1b. Legacy-tag `.json` whose state matches keeps state bit-identical with NO drape-dropped warning.
    for tag in LEGACY_TEMPLATE_FORMATS {
        let mut raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&valid_path).unwrap()).unwrap();
        raw["template"]["format"] = serde_json::Value::String((*tag).to_owned());
        // Recompute signature under the legacy tag (just as an older build wrote it).
        let compiled = valid.template.compile().unwrap();
        let mut legacy_proj = valid.clone();
        legacy_proj.template.format = (*tag).to_owned();
        let legacy_sig = mesh_signature(&legacy_proj.template, &compiled).unwrap();
        raw["mesh_signature"] = serde_json::Value::String(legacy_sig.clone());
        let legacy_path = dir.join(format!("legacy-{tag}.json"));
        std::fs::write(&legacy_path, serde_json::to_string_pretty(&raw).unwrap()).unwrap();

        let (loaded_legacy, warnings_legacy) =
            FittingProject::load_with_warnings(&legacy_path).unwrap();
        assert_eq!(
            warnings_legacy,
            vec![fitting::LEGACY_DOCUMENT_WARNING.to_owned()],
            "legacy-tag matching cache must only emit LEGACY_DOCUMENT_WARNING, got {warnings_legacy:?}"
        );
        assert_state_bits_eq(
            loaded_legacy.state.as_ref().unwrap(),
            valid.state.as_ref().unwrap(),
        );
        assert_eq!(
            loaded_legacy.mesh_signature.as_deref(),
            Some(legacy_sig.as_str())
        );
        loaded_legacy.compile().unwrap();
    }

    // 2. Same stale project saved as `.json` and as `.fcraft` gives the exact same outcome and warning:
    //    (a) vertex-count mismatch; (b) same vertex count, different mesh/signature.
    let fcraft_extract_root = dir.join("extract");
    std::fs::create_dir_all(&fcraft_extract_root).unwrap();

    for (label, mutate_template) in [
        (
            "vertex_count_diff",
            (|t: &mut GarmentTemplate| {
                t.panels[0].pattern.nx += 1;
            }) as fn(&mut GarmentTemplate),
        ),
        (
            "same_count_sig_diff",
            (|t: &mut GarmentTemplate| {
                // Swap nx/ny so vertex count stays identical while mesh signature changes.
                let nx = t.panels[0].pattern.nx;
                let ny = t.panels[0].pattern.ny;
                t.panels[0].pattern.nx = ny + 1;
                t.panels[0].pattern.ny = nx;
                // Adjust back if nx == ny so vertex count is identical: use nx=3, ny=4 vs nx=4, ny=3.
                t.panels[0].pattern.nx = 4;
                t.panels[0].pattern.ny = 3;
            }) as fn(&mut GarmentTemplate),
        ),
    ] {
        let mut base = make_valid_project();
        if label == "same_count_sig_diff" {
            base.template.panels[0].pattern.nx = 3;
            base.template.panels[0].pattern.ny = 4;
            let scene = base.compile().unwrap();
            let sig = mesh_signature(&base.template, &scene.garment).unwrap();
            base.state = Some(scene.state);
            base.mesh_signature = Some(sig);
        }
        // Save a valid `.fcraft` first, then rewrite `project.json` inside the archive with the
        // mutated template so the `.fcraft` cache stays from the original mesh.
        let fcraft_path = dir.join(format!("stale-{label}.fcraft"));
        fcraft::save(&base, &fcraft_path).unwrap();

        let mut mutated = base.clone();
        mutate_template(&mut mutated.template);

        // Patch `project.json` inside the `.fcraft` archive to use `mutated.template` while
        // keeping the original cache files and manifest hash updated for `project.json`.
        {
            use std::io::{Cursor, Read, Write};
            let orig_bytes = std::fs::read(&fcraft_path).unwrap();
            let mut zip_in = zip::ZipArchive::new(Cursor::new(orig_bytes)).unwrap();
            let mut entries = Vec::new();
            for i in 0..zip_in.len() {
                let mut f = zip_in.by_index(i).unwrap();
                let mut data = Vec::new();
                f.read_to_end(&mut data).unwrap();
                entries.push((f.name().to_owned(), data));
            }
            let mut new_project_bytes = Vec::new();
            for (name, data) in &mut entries {
                if name == "project.json" {
                    let mut proj_in_zip: FittingProject = serde_json::from_slice(data).unwrap();
                    proj_in_zip.template = mutated.template.clone();
                    *data = serde_json::to_vec_pretty(&proj_in_zip).unwrap();
                    new_project_bytes = data.clone();
                }
            }
            let new_hash = fcraft::sha256_hex(&new_project_bytes);
            for (name, data) in &mut entries {
                if name == "manifest.json" {
                    let mut m: serde_json::Value = serde_json::from_slice(data).unwrap();
                    m["entries"]["project.json"]["sha256"] =
                        serde_json::Value::String(new_hash.clone());
                    m["entries"]["project.json"]["bytes"] =
                        serde_json::Value::from(new_project_bytes.len() as u64);
                    *data = serde_json::to_vec_pretty(&m).unwrap();
                }
            }
            let mut out = Vec::new();
            {
                let mut zw = zip::ZipWriter::new(Cursor::new(&mut out));
                for (name, data) in entries {
                    let opts = if name == "mimetype" {
                        zip::write::SimpleFileOptions::default()
                            .compression_method(zip::CompressionMethod::Stored)
                    } else {
                        zip::write::SimpleFileOptions::default()
                            .compression_method(zip::CompressionMethod::Deflated)
                    };
                    zw.start_file(name, opts).unwrap();
                    zw.write_all(&data).unwrap();
                }
                zw.finish().unwrap();
            }
            std::fs::write(&fcraft_path, out).unwrap();
        }

        let json_path = dir.join(format!("stale-{label}.json"));
        write_raw_json(&json_path, &mutated);
        let disk_before = std::fs::read(&json_path).unwrap();

        let (json_proj, json_warnings) = FittingProject::load_with_warnings(&json_path).unwrap();
        let disk_after = std::fs::read(&json_path).unwrap();
        assert_eq!(
            disk_before, disk_after,
            "{label}: opening a stale .json must never write to disk"
        );

        let fcraft_opened = fcraft::open_in(&fcraft_path, &fcraft_extract_root).unwrap();

        assert!(
            json_proj.state.is_none() && json_proj.mesh_signature.is_none(),
            "{label}: stale .json must clear state and mesh_signature"
        );
        assert!(
            fcraft_opened.project.state.is_none() && fcraft_opened.project.mesh_signature.is_none(),
            "{label}: stale .fcraft must clear state and mesh_signature"
        );
        assert_eq!(
            json_warnings, fcraft_opened.warnings,
            "{label}: .json and .fcraft warnings must match verbatim"
        );
        assert_eq!(json_warnings.len(), 1);
        assert!(
            json_warnings[0].starts_with("The saved drape was dropped ("),
            "{label}: unexpected warning {:?}",
            json_warnings
        );

        // Compiles cleanly and starts from flat placement.
        let compiled = json_proj
            .compile()
            .expect("stale .json after load must compile cleanly");
        assert_eq!(compiled.state.x, compiled.garment.initial_state.x);

        // Non-test `load()` caller: `HeadlessSession::open` must open and surface the warning.
        let session = HeadlessSession::open(&json_path, HeadlessOptions::default())
            .expect("HeadlessSession::open must succeed on stale-cache .json");
        assert!(
            session.status.contains("The saved drape was dropped"),
            "{label}: HeadlessSession::open must report dropped drape in status, got {:?}",
            session.status
        );
    }

    // 3. State present with `mesh_signature = None` is treated identically to a mismatch.
    let mut unsigned = make_valid_project();
    unsigned.mesh_signature = None;
    let unsigned_path = dir.join("unsigned.json");
    write_raw_json(&unsigned_path, &unsigned);
    let (loaded_unsigned, warnings_unsigned) =
        FittingProject::load_with_warnings(&unsigned_path).unwrap();
    assert!(loaded_unsigned.state.is_none() && loaded_unsigned.mesh_signature.is_none());
    assert_eq!(
        warnings_unsigned,
        vec![
            "The saved drape was dropped (it was made for a different pattern or mesh); simulate again."
        ]
    );
    loaded_unsigned.compile().unwrap();

    // 4. Uncompilable template: `load_with_warnings` returns `Ok` (no new load error) and does NOT
    //    drop `state`.
    let mut broken = make_valid_project();
    broken.template.panels[0].fabric = "missing_fabric".into();
    let broken_path = dir.join("broken-template.json");
    write_raw_json(&broken_path, &broken);
    let (loaded_broken, warnings_broken) =
        FittingProject::load_with_warnings(&broken_path).unwrap();
    assert!(
        loaded_broken.state.is_some(),
        "uncompilable template must not drop state on load"
    );
    assert!(
        !warnings_broken
            .iter()
            .any(|w| w.contains("The saved drape was dropped")),
        "uncompilable template must not emit drape-dropped warning: {warnings_broken:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Owner decision (b5e): panel-level OGC fallback (`legacy if OGC accepts, else arrangement if it
/// succeeds, else legacy`, with no boundary-identity condition) plus a single order-independent
/// garment-level retry using legacy for all OGC-refused panels whenever the first compile fails.
/// Covers:
/// - Two panels with an OGC-refused near-miss panel (unsewn and `allow_ease: true`): rescues via
///   arrangement, zero OGC-refused faces, `VbdSolver::new` + `step` succeed (fails on `4041f9b`).
/// - Synthetic multi-near-miss panel (`>= 6` OGC-refused legacy faces from `< 10 µm` lines):
///   rescues cleanly via arrangement and drapes (fails on `4041f9b`).
/// - Same two-panel garment with `!allow_ease` seam on the moved boundary: garment-level retry
///   compiles with the legacy mesh, identical to `71da698` (fails on `ad5a5e6`).
/// - Both kinds in one garment: all OGC-refused panels fall back to legacy across every panel and
///   seam permutation (6 × 2 = 12 orders).
/// - Both-fail garment: returns the second (legacy/`71da698`) error, order-independently.
/// - Save & reload (`.json` and `.fcraft`) when retry was used stores and matches the retry
///   (legacy-mesh) signature; a legacy-signed state on a newly rescued garment is dropped at load.
#[test]
fn ogc_refused_panel_rule_and_garment_level_retry() {
    let mat = Material::default();
    let settings = MeshingSettings {
        target_edge_m: 0.025,
        ..Default::default()
    };

    let count_ogc_refused = |mesh: &fashioncraft::model::Mesh| -> usize {
        mesh.triangles
            .iter()
            .filter(|t| {
                let a = mesh.uv[t.vertices[0]].extend(0.0);
                let b = mesh.uv[t.vertices[1]].extend(0.0);
                let c = mesh.uv[t.vertices[2]].extend(0.0);
                (b - a).cross(c - a).length_squared() < 1e-24
            })
            .count()
    };

    let make_near_miss_panel = |line_prefix: &str| {
        let mut p = rect_poly(0.2, 0.2, settings.clone());
        p.lines.push(line(
            &format!("{line_prefix}1"),
            &[(0.05, 0.10), (0.10, 0.10), (0.1000012, 0.10), (0.15, 0.10)],
            false,
        ));
        p.lines.push(line(
            &format!("{line_prefix}2"),
            &[(0.10, 0.1000005), (0.10, 0.15)],
            false,
        ));
        p
    };

    let p0_poly = make_near_miss_panel("l");
    let p0_legacy = p0_poly
        .build_legacy_direct(&mat)
        .expect("1.2 µm near-miss panel must compile on legacy direct path");
    assert!(
        count_ogc_refused(&p0_legacy.mesh) > 0,
        "precondition: legacy mesh must have OGC-refused triangles"
    );

    let mut p1_poly = rect_poly(0.2, 0.2, settings.clone());
    p1_poly
        .lines
        .push(line("mate", &[(0.10, 0.1000005), (0.10, 0.15)], false));

    let make_two_panel = |with_seam: bool, allow_ease: bool, mate_end_y: f64| {
        let mut mate_poly = rect_poly(0.2, 0.2, settings.clone());
        mate_poly.lines.push(line(
            "mate",
            &[(0.10, 0.1000005), (0.10, mate_end_y)],
            false,
        ));
        let mut tmpl = single_panel_template(p0_poly.clone(), 0.2);
        let mut p1 = tmpl.panels[0].clone();
        p1.id = "p1".into();
        p1.name = "p1".into();
        p1.polygon = Some(mate_poly);
        p1.placement = Placement {
            translation: DVec3::new(0.5, 0.0, 0.0),
            rotation_degrees: DVec3::ZERO,
        };
        tmpl.panels.push(p1);
        if with_seam {
            tmpl.seams.push(SeamSpec {
                id: "s0".into(),
                a: BoundaryRef {
                    panel: "p0".into(),
                    side: Side::Bottom,
                    edge: Some("l2".into()),
                    range: [0.0, 1.0],
                    reversed: false,
                },
                a_tail: vec![],
                b: BoundaryRef {
                    panel: "p1".into(),
                    side: Side::Bottom,
                    edge: Some("mate".into()),
                    range: [0.0, 1.0],
                    reversed: false,
                },
                b_tail: vec![],
                reverse_b: false,
                stiffness: 50_000.0,
                allow_ease,
                notches: vec![],
            });
        }
        tmpl
    };

    // 1. Two panels, unsewn AND sewn with `allow_ease: true`: rescues via arrangement, zero
    //    OGC-refused triangles, and `VbdSolver::new` accepts (fails on 4041f9b).
    //    - Unsewn: one VBD step runs cleanly.
    //    - Original `allow_ease` fixture (`p1` at `(0.5, 0.0, 0.0)`): `b59771d` silently
    //      committed a crushed face (`|cross|^2 = 6.88e-25 < 1e-24`) on Step 0 here and failed on
    //      Step 1; pre-commit validation now refuses Step 0 with a localized `p0` diagnostic and
    //      leaves `state` bit-identical.
    //    - Gentle `allow_ease` variant (same rescued mesh, `p1` facing `p0` across a 5 mm `+Z`
    //      draping gap): runs 10 steps cleanly with every triangle above `1e-24` and finite state.
    let step_settings = VbdSettings {
        dt: 1.0 / 240.0,
        iterations: 2,
        ..Default::default()
    };
    {
        let tmpl = make_two_panel(false, true, 0.15);
        let compiled = tmpl
            .compile()
            .unwrap_or_else(|e| panic!("unsewn: compile failed: {e}"));
        assert_eq!(
            count_ogc_refused(&compiled.mesh),
            0,
            "unsewn: rescued arrangement mesh must have 0 OGC-refused triangles"
        );
        let mut state = compiled.initial_state.clone();
        let mut solver = VbdSolver::new(std::sync::Arc::new(compiled), None, &state)
            .unwrap_or_else(|e| panic!("unsewn: VbdSolver::new failed: {e}"));
        solver
            .step(&mut state, &step_settings, None)
            .unwrap_or_else(|e| panic!("unsewn: VBD step failed: {e}"));
        assert!(state.x.iter().all(|p| p.is_finite()));
    }
    {
        let tmpl = make_two_panel(true, true, 0.15);
        let compiled = tmpl
            .compile()
            .unwrap_or_else(|e| panic!("allow_ease: compile failed: {e}"));
        assert_eq!(
            count_ogc_refused(&compiled.mesh),
            0,
            "allow_ease: rescued arrangement mesh must have 0 OGC-refused triangles"
        );
        let mut state = compiled.initial_state.clone();
        let mut solver = VbdSolver::new(std::sync::Arc::new(compiled), None, &state)
            .unwrap_or_else(|e| panic!("allow_ease: VbdSolver::new failed: {e}"));
        let before = state.clone();
        let err = solver
            .step(&mut state, &step_settings, None)
            .expect_err("allow_ease: large 50 cm coplanar seam pull must be refused before commit");
        assert!(
            err.contains("OGC degenerate face") && err.contains("p0"),
            "allow_ease: expected localized p0 degenerate-face error, got: {err}"
        );
        assert_eq!(
            state.time.to_bits(),
            before.time.to_bits(),
            "allow_ease: state.time must be bit-identical after refusal"
        );
        assert_eq!(state.x.len(), before.x.len());
        assert_eq!(state.v.len(), before.v.len());
        for (i, (after_x, before_x)) in state.x.iter().zip(&before.x).enumerate() {
            assert_eq!(
                [
                    after_x.x.to_bits(),
                    after_x.y.to_bits(),
                    after_x.z.to_bits()
                ],
                [
                    before_x.x.to_bits(),
                    before_x.y.to_bits(),
                    before_x.z.to_bits()
                ],
                "allow_ease: state.x[{i}] must be bit-identical after refusal"
            );
        }
        for (i, (after_v, before_v)) in state.v.iter().zip(&before.v).enumerate() {
            assert_eq!(
                [
                    after_v.x.to_bits(),
                    after_v.y.to_bits(),
                    after_v.z.to_bits()
                ],
                [
                    before_v.x.to_bits(),
                    before_v.y.to_bits(),
                    before_v.z.to_bits()
                ],
                "allow_ease: state.v[{i}] must be bit-identical after refusal"
            );
        }
    }
    {
        let mut tmpl = make_two_panel(true, true, 0.15);
        // Align `mate` with `l2` in XY and separate `p1` by a 5 mm physical draping gap in `+Z`.
        tmpl.panels[1].placement.translation = DVec3::new(0.0, 0.0, 0.005);
        let compiled = std::sync::Arc::new(
            tmpl.compile()
                .unwrap_or_else(|e| panic!("allow_ease_gentle: compile failed: {e}")),
        );
        assert_eq!(
            count_ogc_refused(&compiled.mesh),
            0,
            "allow_ease_gentle: rescued arrangement mesh must have 0 OGC-refused triangles"
        );
        let mut state = compiled.initial_state.clone();
        let mut solver = VbdSolver::new(compiled.clone(), None, &state)
            .unwrap_or_else(|e| panic!("allow_ease_gentle: VbdSolver::new failed: {e}"));
        let gentle_settings = VbdSettings::default();
        for step_idx in 0..10 {
            solver
                .step(&mut state, &gentle_settings, None)
                .unwrap_or_else(|e| panic!("allow_ease_gentle: VBD step {step_idx} failed: {e}"));
            assert!(
                state.x.iter().all(|p| p.is_finite()) && state.v.iter().all(|v| v.is_finite()),
                "allow_ease_gentle: non-finite state after step {step_idx}"
            );
            for (ti, tri) in compiled.mesh.triangles.iter().enumerate() {
                let a = state.x[tri.vertices[0]];
                let b = state.x[tri.vertices[1]];
                let c = state.x[tri.vertices[2]];
                let cross_sq = (b - a).cross(c - a).length_squared();
                assert!(
                    cross_sq > 1e-24,
                    "allow_ease_gentle: triangle {ti} crushed to |cross|^2 = {cross_sq:e} on step {step_idx}"
                );
            }
        }
        assert!(state.x.iter().all(|p| p.is_finite()) && state.v.iter().all(|v| v.is_finite()));
        assert!(compiled.mesh.triangles.iter().all(|tri| {
            let a = state.x[tri.vertices[0]];
            let b = state.x[tri.vertices[1]];
            let c = state.x[tri.vertices[2]];
            (b - a).cross(c - a).length_squared() > 1e-24
        }));
    }

    // 2. Synthetic multi-near-miss panel (several `< 10 µm` line pairs, legacy mesh has many
    //    OGC-refused triangles in `1e-14..5e-13 m²`, arrangement rescues cleanly and drapes).
    {
        let mut multi = rect_poly(0.50, 0.50, settings.clone());
        for idx in 0..6 {
            let y = 0.08 + idx as f64 * 0.065;
            let x = 0.12 + idx as f64 * 0.05;
            multi.lines.push(line(
                &format!("h_{idx}"),
                &[(0.04, y), (x, y), (x + 1.2e-6, y), (0.46, y)],
                false,
            ));
            multi.lines.push(line(
                &format!("v_{idx}"),
                &[(x, y + 5e-7), (x, y + 0.035)],
                false,
            ));
        }
        assert_eq!(
            multi.domain_validation_kind().unwrap(),
            "legacy_disjoint_with_fallback"
        );
        let legacy_multi = multi
            .build_legacy_direct(&mat)
            .expect("multi near-miss panel must compile on legacy direct path");
        let refused_legacy = count_ogc_refused(&legacy_multi.mesh);
        assert!(
            refused_legacy >= 6,
            "synthetic multi-near-miss panel precondition: expected >= 6 OGC-refused legacy triangles, got {refused_legacy}"
        );
        let compiled_multi = single_panel_template(multi, 0.2)
            .compile()
            .expect("synthetic multi-near-miss panel must compile via arrangement");
        assert_eq!(
            count_ogc_refused(&compiled_multi.mesh),
            0,
            "synthetic multi-near-miss panel must have 0 OGC-refused triangles after rescue"
        );
        let mut state = compiled_multi.initial_state.clone();
        let mut solver = VbdSolver::new(std::sync::Arc::new(compiled_multi), None, &state)
            .expect("VbdSolver::new must accept rescued multi-near-miss panel");
        solver
            .step(
                &mut state,
                &VbdSettings {
                    dt: 1.0 / 240.0,
                    iterations: 2,
                    ..Default::default()
                },
                None,
            )
            .expect("one VBD step must run on rescued multi-near-miss panel");
        assert!(state.x.iter().all(|p| p.is_finite()));
    }

    // 3. Same two-panel garment with `!allow_ease` on the moved boundary `l2`:
    //    garment-level retry compiles with legacy mesh identically to `71da698` (fails on ad5a5e6).
    let strict_tmpl = make_two_panel(true, false, 0.15);
    let strict_compiled = strict_tmpl
        .compile()
        .expect("!allow_ease seam on moved boundary must compile via garment-level legacy retry");
    let p0_range = &strict_compiled.panels[0];
    assert_eq!(
        &strict_compiled.mesh.uv[p0_range.vertices.clone()],
        p0_legacy.mesh.uv.as_slice(),
        "retry garment must use exact legacy UV for p0"
    );
    assert_eq!(strict_compiled.seams.len(), 1);
    assert!(
        (strict_compiled.seams[0].lengths[0] - 0.049_999_5).abs() < 1e-12,
        "retry garment seam length must match pre-snap legacy l2 (0.0499995 m), got {}",
        strict_compiled.seams[0].lengths[0]
    );

    // 4. Both kinds in one garment: Panel A (OGC-refused, unsewn / allow_ease), Panel B
    //    (OGC-refused, `!allow_ease` seam on moved boundary), Panel C (mate). Every panel & seam
    //    permutation (6 × 2 = 12 orders) must compile with legacy for BOTH A and B identically.
    let pa_poly = make_near_miss_panel("a");
    let pb_poly = make_near_miss_panel("b");
    let pa_legacy = pa_poly.build_legacy_direct(&mat).unwrap();
    let pb_legacy = pb_poly.build_legacy_direct(&mat).unwrap();
    let pc_legacy = p1_poly.build_legacy_direct(&mat).unwrap();
    let base_panel = single_panel_template(pa_poly.clone(), 0.2).panels.remove(0);
    let make_panel = |id: &str, poly: PolygonPattern, tx: f64| {
        let mut p = base_panel.clone();
        p.id = id.into();
        p.name = id.into();
        p.polygon = Some(poly);
        p.placement = Placement {
            translation: DVec3::new(tx, 0.0, 0.0),
            rotation_degrees: DVec3::ZERO,
        };
        p
    };
    let panel_a = make_panel("pa", pa_poly, 0.0);
    let panel_b = make_panel("pb", pb_poly, 0.4);
    let panel_c = make_panel("pc", p1_poly.clone(), 0.8);

    let seam_allow = SeamSpec {
        id: "s_allow".into(),
        a: BoundaryRef {
            panel: "pa".into(),
            side: Side::Bottom,
            edge: Some("a2".into()),
            range: [0.0, 1.0],
            reversed: false,
        },
        a_tail: vec![],
        b: BoundaryRef {
            panel: "pc".into(),
            side: Side::Bottom,
            edge: Some("left".into()),
            range: [0.0, 1.0],
            reversed: false,
        },
        b_tail: vec![],
        reverse_b: false,
        stiffness: 50_000.0,
        allow_ease: true,
        notches: vec![],
    };
    let seam_strict = SeamSpec {
        id: "s_strict".into(),
        a: BoundaryRef {
            panel: "pb".into(),
            side: Side::Bottom,
            edge: Some("b2".into()),
            range: [0.0, 1.0],
            reversed: false,
        },
        a_tail: vec![],
        b: BoundaryRef {
            panel: "pc".into(),
            side: Side::Bottom,
            edge: Some("mate".into()),
            range: [0.0, 1.0],
            reversed: false,
        },
        b_tail: vec![],
        reverse_b: false,
        stiffness: 50_000.0,
        allow_ease: false,
        notches: vec![],
    };

    let all_panels = [panel_a, panel_b, panel_c];
    let panel_perms = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    let seam_perms = [[false, true], [true, false]];
    for perm in panel_perms {
        for sp in seam_perms {
            let mut tmpl = single_panel_template(p1_poly.clone(), 0.2);
            tmpl.panels = perm.into_iter().map(|i| all_panels[i].clone()).collect();
            tmpl.seams = if sp[0] {
                vec![seam_strict.clone(), seam_allow.clone()]
            } else {
                vec![seam_allow.clone(), seam_strict.clone()]
            };
            let compiled = tmpl.compile().unwrap_or_else(|e| {
                panic!(
                    "mixed garment perm={perm:?} seam_strict_first={} failed: {e}",
                    sp[0]
                )
            });
            for (id, expected_legacy) in
                [("pa", &pa_legacy), ("pb", &pb_legacy), ("pc", &pc_legacy)]
            {
                let pr = compiled.panels.iter().find(|r| r.id == id).unwrap();
                assert_eq!(
                    &compiled.mesh.uv[pr.vertices.clone()],
                    expected_legacy.mesh.uv.as_slice(),
                    "mixed garment perm={perm:?} seam_strict_first={}: panel {id} must use legacy mesh",
                    sp[0]
                );
            }
            let s_strict = compiled.seams.iter().find(|s| s.id == "s_strict").unwrap();
            assert!((s_strict.lengths[0] - 0.049_999_5).abs() < 1e-12);
            let s_allow = compiled.seams.iter().find(|s| s.id == "s_allow").unwrap();
            assert!((s_allow.lengths[0] - 0.049_999_5).abs() < 1e-12);
        }
    }

    // 5. Both-fail garment: when both Pass 1 and Pass 2 fail (e.g. `!allow_ease` mate differs by
    //    5 mm), `compile()` returns the second (legacy / `71da698`) error, naming the legacy
    //    length rather than the arrangement length.
    let both_fail = make_two_panel(true, false, 0.155);
    let err_both_fail = both_fail
        .compile()
        .expect_err("5 mm !allow_ease mismatch must fail both passes");
    assert!(
        err_both_fail.contains("0.049999") && !err_both_fail.contains("0.050000"),
        "expected legacy-retry seam length error (0.049999 m, not arrangement 0.050000 m), got: {err_both_fail}"
    );
    // Also verify order independence when panel order is reversed in both-fail case.
    let mut both_fail_rev = both_fail.clone();
    both_fail_rev.panels.reverse();
    let err_both_fail_rev = both_fail_rev.compile().unwrap_err();
    assert_eq!(err_both_fail, err_both_fail_rev);

    // 6. Save & reload test when the garment-level retry was used (`.json` and `.fcraft`),
    //    verifying the stored `mesh_signature` equals the retry (legacy) mesh signature, and
    //    verifying that a legacy-signed state on a newly rescued (`allow_ease: true`) garment is
    //    dropped cleanly at read time.
    let dir = std::env::temp_dir().join(format!(
        "fashioncraft-b5e-retry-save-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let avatar_path = dir.join("box.obj");
    std::fs::write(
        &avatar_path,
        "v -0.15 0.95 -0.1\nv 0.15 0.95 -0.1\nv 0.15 1.45 -0.1\nv -0.15 1.45 -0.1\n\
         v -0.15 0.95 0.1\nv 0.15 0.95 0.1\nv 0.15 1.45 0.1\nv -0.15 1.45 0.1\n\
         f 1 3 2\nf 1 4 3\nf 5 6 7\nf 5 7 8\nf 1 2 6\nf 1 6 5\nf 4 8 7\nf 4 7 3\nf 1 5 8\nf 1 8 4\nf 2 3 7\nf 2 7 6\n",
    )
    .unwrap();

    // 6a. Retry garment (`!allow_ease`): save & reload `.json` and `.fcraft`.
    let mut retry_proj = FittingProject::basic(GarmentKind::Tshirt, 0, avatar_path.clone());
    retry_proj.template = strict_tmpl.clone();
    let mut retry_scene = retry_proj.compile().unwrap();
    for (k, x) in retry_scene.state.x.iter_mut().enumerate() {
        x.y += (k as f64 * 0.13).sin() * 1e-4;
    }
    retry_scene.state.time = 0.125;
    let expected_retry_sig = mesh_signature(&retry_proj.template, &strict_compiled).unwrap();
    retry_proj.state = Some(retry_scene.state.clone());
    retry_proj.mesh_signature = Some(expected_retry_sig.clone());

    let retry_json = dir.join("retry.json");
    retry_proj.save(&retry_json).unwrap();
    let (reloaded_json, w_json) = FittingProject::load_with_warnings(&retry_json).unwrap();
    assert!(
        w_json.is_empty(),
        "retry .json reload must emit no warnings, got {w_json:?}"
    );
    assert_eq!(
        reloaded_json.mesh_signature.as_deref(),
        Some(expected_retry_sig.as_str()),
        "retry .json must store the legacy-retry mesh_signature"
    );
    assert_eq!(reloaded_json.state.as_ref().unwrap().x, retry_scene.state.x);
    reloaded_json.compile().unwrap();

    let retry_fcraft = dir.join("retry.fcraft");
    fcraft::save(&retry_proj, &retry_fcraft).unwrap();
    let fcraft_extract = dir.join("extract");
    let opened_fcraft = fcraft::open_in(&retry_fcraft, &fcraft_extract).unwrap();
    assert!(
        opened_fcraft.warnings.is_empty(),
        "retry .fcraft reload must emit no warnings, got {:?}",
        opened_fcraft.warnings
    );
    assert_eq!(
        opened_fcraft.project.mesh_signature.as_deref(),
        Some(expected_retry_sig.as_str()),
        "retry .fcraft must store the legacy-retry mesh_signature"
    );
    assert_eq!(
        opened_fcraft.project.state.as_ref().unwrap().x,
        retry_scene.state.x
    );
    opened_fcraft.project.compile().unwrap();

    // 6b. Newly rescued garment (`allow_ease: true`): save & reload succeeds with arrangement
    //     signature, while a stale legacy-mesh state+signature (as saved on 71da698/4041f9b) is
    //     dropped cleanly at read time.
    let rescued_tmpl = make_two_panel(true, true, 0.15);
    let rescued_compiled = rescued_tmpl.compile().unwrap();
    let rescued_sig = mesh_signature(&rescued_tmpl, &rescued_compiled).unwrap();
    assert_ne!(
        rescued_sig, expected_retry_sig,
        "rescued arrangement signature must differ from legacy-retry signature"
    );
    let mut rescued_proj = FittingProject::basic(GarmentKind::Tshirt, 0, avatar_path);
    rescued_proj.template = rescued_tmpl;
    rescued_proj.state = Some(rescued_compiled.initial_state.clone());
    rescued_proj.mesh_signature = Some(rescued_sig.clone());
    let rescued_json = dir.join("rescued.json");
    rescued_proj.save(&rescued_json).unwrap();
    let (loaded_rescued, w_rescued) = FittingProject::load_with_warnings(&rescued_json).unwrap();
    assert!(w_rescued.is_empty(), "got {w_rescued:?}");
    assert_eq!(
        loaded_rescued.mesh_signature.as_deref(),
        Some(rescued_sig.as_str())
    );

    // Inject the stale legacy state & signature onto the rescued template (simulating a file saved
    // under 71da698/4041f9b opened under this build).
    let mut stale_rescued = rescued_proj;
    stale_rescued.state = Some(retry_scene.state);
    stale_rescued.mesh_signature = Some(expected_retry_sig);
    let stale_rescued_path = dir.join("stale-rescued.json");
    std::fs::write(
        &stale_rescued_path,
        serde_json::to_string_pretty(&stale_rescued).unwrap(),
    )
    .unwrap();
    let (loaded_stale, w_stale) = FittingProject::load_with_warnings(&stale_rescued_path).unwrap();
    assert!(loaded_stale.state.is_none() && loaded_stale.mesh_signature.is_none());
    assert_eq!(w_stale.len(), 1);
    assert!(
        w_stale[0].starts_with("The saved drape was dropped ("),
        "expected dropped-drape warning, got {w_stale:?}"
    );
    loaded_stale.compile().unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// Measures and verifies OGC-refused probe rescue coverage across the 22 worker probes and
/// the full 55-probe snapped + unsnapped suite (37 snapped + 18 unsnapped) under the panel rule:
/// every snapped probe whose arrangement succeeds (`>= 2.0°`) is rescued with 0 OGC-refused faces,
/// while `< 2.0°` and unsnapped probes whose arrangement fails keep their unmodified legacy mesh.
#[test]
fn ogc_refused_probe_rescue_coverage() {
    let mat = Material::default();
    let has_ogc_refused = |mesh: &fashioncraft::model::Mesh| -> bool {
        mesh.triangles.iter().any(|t| {
            let a = mesh.uv[t.vertices[0]].extend(0.0);
            let b = mesh.uv[t.vertices[1]].extend(0.0);
            let c = mesh.uv[t.vertices[2]].extend(0.0);
            (b - a).cross(c - a).length_squared() < 1e-24
        })
    };

    // Build the 22 worker OGC-refused probes:
    // - `near-miss:0.4um-0.5deg` (fails arrangement `< 2.0°` -> keeps legacy)
    // - `mac2:1.2um` (rescued by arrangement)
    // - 20 probes: gaps {0.2, 0.3, 0.4, 0.5, 0.6} µm × angles {2.5°, 5°, 15°, 90°}
    let mut worker_22: Vec<(String, PolygonPattern)> = Vec::new();
    {
        let mut p = rect_poly(
            0.5,
            0.5,
            MeshingSettings {
                target_edge_m: 0.05,
                ..Default::default()
            },
        );
        p.lines
            .push(line("base_line", &[(0.10, 0.25), (0.40, 0.25)], false));
        let rad = 0.5_f64.to_radians();
        let s = DVec2::new(0.20, 0.25 + 4e-7);
        let e = s + DVec2::new(rad.cos(), rad.sin()) * 0.15;
        p.lines
            .push(line("near_acute", &[(s.x, s.y), (e.x, e.y)], false));
        worker_22.push(("near-miss:0.4um-0.5deg".into(), p));
    }
    {
        let mut p = rect_poly(
            0.2,
            0.2,
            MeshingSettings {
                target_edge_m: 0.025,
                ..Default::default()
            },
        );
        p.lines.push(line(
            "l1",
            &[(0.05, 0.10), (0.10, 0.10), (0.1000012, 0.10), (0.15, 0.10)],
            false,
        ));
        p.lines
            .push(line("l2", &[(0.10, 0.1000005), (0.10, 0.15)], false));
        worker_22.push(("mac2:1.2um".into(), p));
    }
    for &gap_um in &[0.2_f64, 0.3, 0.4, 0.5, 0.6] {
        for &ang_deg in &[2.5_f64, 5.0, 15.0, 90.0] {
            let mut p = rect_poly(
                0.5,
                0.5,
                MeshingSettings {
                    target_edge_m: 0.05,
                    ..Default::default()
                },
            );
            p.lines
                .push(line("l1", &[(0.10, 0.25), (0.40, 0.25)], false));
            let rad = ang_deg.to_radians();
            let s = DVec2::new(0.20, 0.25 + gap_um * 1e-6);
            let e = s + DVec2::new(rad.cos(), rad.sin()) * 0.15;
            p.lines.push(line("l2", &[(s.x, s.y), (e.x, e.y)], false));
            worker_22.push((format!("probe:{gap_um:.1}um-{ang_deg:.1}deg"), p));
        }
    }
    assert_eq!(worker_22.len(), 22);

    let mut rescued_22 = 0usize;
    for (label, poly) in &worker_22 {
        let leg = poly
            .build_legacy_direct(&mat)
            .unwrap_or_else(|e| panic!("{label}: legacy direct failed: {e}"));
        assert!(
            has_ogc_refused(&leg.mesh),
            "{label}: precondition failed — legacy mesh is not OGC-refused"
        );
        let built = poly
            .build(&mat)
            .unwrap_or_else(|e| panic!("{label}: build failed: {e}"));
        if !has_ogc_refused(&built.mesh) {
            rescued_22 += 1;
            let x: Vec<DVec3> = built.mesh.uv.iter().map(|p| p.extend(0.0)).collect();
            let tris: Vec<[usize; 3]> = built.mesh.triangles.iter().map(|t| t.vertices).collect();
            OgcWorld::new(&x, tris, x.len(), std::iter::empty::<[usize; 2]>())
                .unwrap_or_else(|e| panic!("{label}: rescued mesh failed OgcWorld::new: {e}"));
        } else {
            assert_eq!(
                built.mesh.uv, leg.mesh.uv,
                "{label}: unrescued panel must fall back to exact legacy mesh"
            );
        }
    }
    // 21 / 22 rescued (every probe except `near-miss:0.4um-0.5deg` whose 0.5° angle fails < 2.0°).
    assert_eq!(
        rescued_22, 21,
        "expected 21/22 worker OGC-refused probes rescued (only 0.4µm@0.5° keeps legacy)"
    );

    // Also measure the full 55-probe suite matching `review-v029-b5d.md`:
    // - 37 snapped OGC-refused probes (`near-miss:0.4um-0.5deg`, `mac2:1.2um`, and
    //   `{0.2, 0.3, 0.4, 0.5, 0.6} µm × {2.5°, 3°, 5°, 10°, 15°, 45°, 90°}`),
    // - 18 unsnapped OGC-refused probes (`Hole` corner near `Outer`, `Outer` reflex corner near
    //   opposite `Outer` edge, and two curved Bézier lines bowing within `{0.2, 0.4, 0.6} µm` at
    //   `target_edge_m in {0.025, 0.05}`, where `PlanarArrangement` moves zero vertices and
    //   produces the same sliver, so the panel rule keeps the unmodified legacy mesh).
    let mut snapped_37: Vec<(String, PolygonPattern)> = Vec::new();
    snapped_37.push(worker_22[0].clone()); // near-miss:0.4um-0.5deg
    snapped_37.push(worker_22[1].clone()); // mac2:1.2um
    for &gap_um in &[0.2_f64, 0.3, 0.4, 0.5, 0.6] {
        for &ang_deg in &[2.5_f64, 3.0, 5.0, 10.0, 15.0, 45.0, 90.0] {
            let mut p = rect_poly(
                0.5,
                0.5,
                MeshingSettings {
                    target_edge_m: 0.05,
                    ..Default::default()
                },
            );
            p.lines
                .push(line("l1", &[(0.10, 0.25), (0.40, 0.25)], false));
            let rad = ang_deg.to_radians();
            let s = DVec2::new(0.20, 0.25 + gap_um * 1e-6);
            let e = s + DVec2::new(rad.cos(), rad.sin()) * 0.15;
            p.lines.push(line("l2", &[(s.x, s.y), (e.x, e.y)], false));
            snapped_37.push((format!("snapped:{gap_um:.1}um-{ang_deg:.1}deg"), p));
        }
    }
    assert_eq!(snapped_37.len(), 37);

    let mut rescued_snapped_37 = 0usize;
    for (label, poly) in &snapped_37 {
        let leg = poly
            .build_legacy_direct(&mat)
            .unwrap_or_else(|e| panic!("{label}: legacy direct failed: {e}"));
        assert!(
            has_ogc_refused(&leg.mesh),
            "{label}: precondition failed — legacy mesh is not OGC-refused"
        );
        let built = poly
            .build(&mat)
            .unwrap_or_else(|e| panic!("{label}: build failed: {e}"));
        if !has_ogc_refused(&built.mesh) {
            rescued_snapped_37 += 1;
            let x: Vec<DVec3> = built.mesh.uv.iter().map(|p| p.extend(0.0)).collect();
            let tris: Vec<[usize; 3]> = built.mesh.triangles.iter().map(|t| t.vertices).collect();
            OgcWorld::new(&x, tris, x.len(), std::iter::empty::<[usize; 2]>())
                .unwrap_or_else(|e| panic!("{label}: rescued mesh failed OgcWorld::new: {e}"));
        } else {
            assert_eq!(built.mesh.uv, leg.mesh.uv);
        }
    }
    assert_eq!(
        rescued_snapped_37, 36,
        "expected 36/37 snapped OGC-refused probes rescued (only 0.4µm@0.5° keeps legacy)"
    );

    let mut unsnapped_18: Vec<(String, PolygonPattern)> = Vec::new();
    for &h in &[0.025_f64, 0.05] {
        let s = MeshingSettings {
            target_edge_m: h,
            ..Default::default()
        };
        for &gap_um in &[0.2_f64, 0.4, 0.6] {
            let g = gap_um * 1e-6;
            // (1) Hole corner near `Outer` bottom edge (immovable Hole + Outer).
            {
                let mut p = rect_poly(0.4, 0.4, s.clone());
                p.holes.push(Hole {
                    points: vec![
                        DVec2::new(0.20, g),
                        DVec2::new(0.15, 0.10),
                        DVec2::new(0.25, 0.10),
                    ],
                    edges: vec!["h0".into(), "h1".into(), "h2".into()],
                });
                unsnapped_18.push((format!("unsnapped_hole:{gap_um:.1}um-h{h}"), p));
            }
            // (2) Outer reflex corner near opposite `Outer` edge (immovable Outer + Outer).
            //     Here `aux` sits 50 mm from the outline (`> EPS_SNAP_M`), so both (1) and (2)
            //     (12/18 probes) take `LegacyDisjoint` while only (3) `unsnapped_bezier` (6/18)
            //     takes `LegacyDisjointWithFallback`. The companion `unsnapped_reflex_fb` loop
            //     below places `aux` 5 µm from `left` to explicitly exercise `LegacyDisjointWithFallback`.
            {
                let mut p = PolygonPattern {
                    points: vec![
                        DVec2::new(0.0, 0.0),
                        DVec2::new(0.40, 0.0),
                        DVec2::new(0.40, 0.40),
                        DVec2::new(0.25, 0.40),
                        DVec2::new(0.20, g),
                        DVec2::new(0.15, 0.40),
                        DVec2::new(0.0, 0.40),
                    ],
                    edges: vec![
                        "b".into(),
                        "r".into(),
                        "tr".into(),
                        "v1".into(),
                        "v2".into(),
                        "tl".into(),
                        "l".into(),
                    ],
                    ..rect_poly(0.4, 0.4, s.clone())
                };
                p.lines
                    .push(line("aux", &[(0.05, 0.10), (0.05, 0.30)], false));
                unsnapped_18.push((format!("unsnapped_reflex:{gap_um:.1}um-h{h}"), p));
            }
            // (3) Two curved Bézier lines whose interior curve samples bow within `g` (immovable
            //     interior curve samples do not snap Line-to-Line).
            {
                let mut p = rect_poly(0.4, 0.4, s.clone());
                p.lines.push(InternalLine {
                    id: "c1".into(),
                    points: vec![DVec2::new(0.05, 0.10), DVec2::new(0.35, 0.10)],
                    tangents: vec![DVec2::new(0.10, 0.12), DVec2::new(0.10, -0.12)],
                    closed: false,
                    group: None,
                });
                let peak_y = 0.10 + 0.75 * 0.12;
                let y2_base = peak_y + g + 0.75 * 0.12;
                p.lines.push(InternalLine {
                    id: "c2".into(),
                    points: vec![DVec2::new(0.05, y2_base), DVec2::new(0.35, y2_base)],
                    tangents: vec![DVec2::new(0.10, -0.12), DVec2::new(0.10, 0.12)],
                    closed: false,
                    group: None,
                });
                unsnapped_18.push((format!("unsnapped_bezier:{gap_um:.1}um-h{h}"), p));
            }
        }
    }
    assert_eq!(unsnapped_18.len(), 18);

    let mut rescued_unsnapped_18 = 0usize;
    for (label, poly) in &unsnapped_18 {
        let leg = poly
            .build_legacy_direct(&mat)
            .unwrap_or_else(|e| panic!("{label}: legacy direct failed: {e}"));
        assert!(
            has_ogc_refused(&leg.mesh),
            "{label}: precondition failed — legacy mesh is not OGC-refused"
        );
        let built = poly
            .build(&mat)
            .unwrap_or_else(|e| panic!("{label}: build failed: {e}"));
        if !has_ogc_refused(&built.mesh) {
            rescued_unsnapped_18 += 1;
        } else {
            assert_eq!(
                built.mesh.uv, leg.mesh.uv,
                "{label}: unsnapped probe whose arrangement fails must keep exact legacy mesh"
            );
        }
    }
    assert_eq!(
        rescued_unsnapped_18, 0,
        "expected 0/18 unsnapped probes rescued (arrangement reproduces sliver -> keeps legacy)"
    );
    assert_eq!(rescued_snapped_37 + rescued_unsnapped_18, 36);

    // Review low 1 (`review-v029-b5e.md`): companion 6 reflex probes with `aux` 5 µm from `left`
    // (`<= EPS_SNAP_M`) so they genuinely enter `LegacyDisjointWithFallback` and attempt
    // `PlanarArrangement::build` + `triangulate_arrangement`, then fall back to the exact legacy
    // mesh because the immovable reflex sliver fails `has_degenerate_material_triangle`.
    let mut unsnapped_reflex_fb_count = 0usize;
    for &h in &[0.025_f64, 0.05] {
        let s = MeshingSettings {
            target_edge_m: h,
            ..Default::default()
        };
        for &gap_um in &[0.2_f64, 0.4, 0.6] {
            let g = gap_um * 1e-6;
            let mut p = PolygonPattern {
                points: vec![
                    DVec2::new(0.0, 0.0),
                    DVec2::new(0.40, 0.0),
                    DVec2::new(0.40, 0.40),
                    DVec2::new(0.25, 0.40),
                    DVec2::new(0.20, g),
                    DVec2::new(0.15, 0.40),
                    DVec2::new(0.0, 0.40),
                ],
                edges: vec![
                    "b".into(),
                    "r".into(),
                    "tr".into(),
                    "v1".into(),
                    "v2".into(),
                    "tl".into(),
                    "l".into(),
                ],
                ..rect_poly(0.4, 0.4, s.clone())
            };
            p.lines
                .push(line("aux", &[(5e-6, 0.20), (0.05, 0.20)], false));
            let label = format!("unsnapped_reflex_fb:{gap_um:.1}um-h{h}");
            assert_eq!(
                p.domain_validation_kind().as_deref(),
                Ok("legacy_disjoint_with_fallback"),
                "{label}: must enter LegacyDisjointWithFallback"
            );
            assert!(p.validate_geometry().is_ok(), "{label}: validate_geometry");
            let leg = p
                .build_legacy_direct(&mat)
                .unwrap_or_else(|e| panic!("{label}: legacy direct failed: {e}"));
            assert!(
                has_ogc_refused(&leg.mesh),
                "{label}: precondition failed — legacy mesh is not OGC-refused"
            );
            let built = p
                .build(&mat)
                .unwrap_or_else(|e| panic!("{label}: build failed: {e}"));
            assert!(
                has_ogc_refused(&built.mesh),
                "{label}: immovable reflex sliver must keep legacy mesh (not rescued)"
            );
            assert_eq!(
                built.mesh.uv, leg.mesh.uv,
                "{label}: fallback must keep exact legacy mesh uv"
            );
            assert!(
                built.junction_vertices.is_empty(),
                "{label}: fallback legacy mesh must keep empty junction_vertices"
            );
            unsnapped_reflex_fb_count += 1;
        }
    }
    assert_eq!(unsnapped_reflex_fb_count, 6);
}

#[test]
fn arrangement_slit_and_narrow_slot_hole_do_not_refine_empty_space() {
    let mat = Material::default();
    let ms = MeshingSettings::default();

    let min_edge_m = |mesh: &fashioncraft::model::Mesh| -> f64 {
        mesh.triangles
            .iter()
            .flat_map(|t| {
                let [a, b, c] = t.vertices;
                [(a, b), (b, c), (c, a)]
            })
            .map(|(u, v)| mesh.uv[u].distance(mesh.uv[v]))
            .fold(f64::INFINITY, f64::min)
    };

    // Baseline: 0.40 x 0.30 m panel without slit, with an outline-touching internal line
    // (taking the arrangement path).
    let mut base_poly = rect_poly(0.40, 0.30, ms.clone());
    base_poly.lines.push(InternalLine {
        id: "guide".into(),
        points: vec![DVec2::new(0.0, 0.17), DVec2::new(0.40, 0.17)],
        tangents: vec![DVec2::ZERO; 2],
        closed: false,
        group: None,
    });
    assert_eq!(base_poly.domain_validation_kind().unwrap(), "arranged");
    let base_built = base_poly.build(&mat).expect("baseline arranged builds");
    let base_verts = base_built.mesh.uv.len();
    eprintln!(
        "SLIT_TABLE baseline_no_slit_arranged: verts={} tris={} min_edge_mm={:.4}",
        base_verts,
        base_built.mesh.triangles.len(),
        min_edge_m(&base_built.mesh) * 1e3
    );

    let mut overrefined: Vec<String> = Vec::new();
    let max_allowed_verts = (base_verts as f64 * 1.5).ceil() as usize;

    // 1. V slit 120 mm deep cut in from top edge (y = 0.30 -> 0.18), widths {0.2, 1.0, 3.0, 10.0} mm,
    //    with an outline-touching horizontal internal line 10 mm below the tip (y = 0.17) AND
    //    also tested with a crossing pair below the tip so both arrangement cases are verified.
    for width_mm in [0.2_f64, 1.0, 3.0, 10.0] {
        let half_w = 0.5 * width_mm * 1e-3;
        let slit_poly = |lines: Vec<InternalLine>| PolygonPattern {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(0.40, 0.0),
                DVec2::new(0.40, 0.30),
                DVec2::new(0.20 + half_w, 0.30),
                DVec2::new(0.20, 0.18),
                DVec2::new(0.20 - half_w, 0.30),
                DVec2::new(0.0, 0.30),
            ],
            edges: vec![
                "bottom".into(),
                "right".into(),
                "top_r".into(),
                "slit_r".into(),
                "slit_l".into(),
                "top_l".into(),
                "left".into(),
            ],
            subdivisions: 0,
            meshing: Some(ms.clone()),
            curves: BTreeMap::new(),
            holes: vec![],
            lines,
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };

        // 1a. Outline-touching internal line (arrangement path)
        let p_touch = slit_poly(vec![InternalLine {
            id: "guide".into(),
            points: vec![DVec2::new(0.0, 0.17), DVec2::new(0.40, 0.17)],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        }]);
        assert_eq!(p_touch.domain_validation_kind().unwrap(), "arranged");
        let built = p_touch
            .build(&mat)
            .unwrap_or_else(|e| panic!("V-slit {width_mm} mm arranged failed: {e}"));
        let verts = built.mesh.uv.len();
        let min_e = min_edge_m(&built.mesh);
        eprintln!(
            "SLIT_TABLE v_slit_touch width_mm={width_mm}: verts={verts} tris={} min_edge_mm={:.4}",
            built.mesh.triangles.len(),
            min_e * 1e3
        );
        if verts > max_allowed_verts {
            overrefined.push(format!(
                "v_slit_touch {width_mm} mm: verts={verts} > {max_allowed_verts}"
            ));
        }
        // Zero OGC-refused triangles, exact area preservation, quality bounds inside cloth.
        let total_area: f64 = built.mesh.triangles.iter().map(|t| t.area).sum();
        let expected_area = 0.40 * 0.30 - 0.5 * (width_mm * 1e-3) * 0.12;
        assert!(
            (total_area - expected_area).abs() < 1e-9,
            "V-slit {width_mm} mm area mismatch: {total_area} vs {expected_area}"
        );
        let q = meshing::quality(&built.mesh.triangles, &ms);
        assert!(
            q.max_metric_triangle_area <= 3.0_f64.sqrt() / 4.0 * (1.0 + 1e-6),
            "V-slit {width_mm} mm exceeded max metric area: {}",
            q.max_metric_triangle_area
        );
        assert!(
            q.min_metric_angle_degrees >= 24.9,
            "V-slit {width_mm} mm material min metric angle dropped below 25°: {:.2}°",
            q.min_metric_angle_degrees
        );
        for name in [
            "bottom", "right", "top_r", "slit_r", "slit_l", "top_l", "left", "guide",
        ] {
            assert!(
                built.boundaries.get(name).is_some_and(|c| c.len() >= 2),
                "V-slit {width_mm} mm missing boundary {name}"
            );
        }
        // Verify OGC accepts the mesh with zero degenerate faces.
        let x: Vec<DVec3> = built.mesh.uv.iter().map(|p| p.extend(0.0)).collect();
        let tris: Vec<[usize; 3]> = built.mesh.triangles.iter().map(|t| t.vertices).collect();
        OgcWorld::new(&x, tris, x.len(), std::iter::empty::<[usize; 2]>())
            .unwrap_or_else(|e| panic!("V-slit {width_mm} mm OgcWorld::new failed: {e}"));

        // 1b. Two crossing internal lines below the tip (arrangement path) + order/reversal check
        let p_cross = slit_poly(vec![
            InternalLine {
                id: "h_line".into(),
                points: vec![DVec2::new(0.05, 0.10), DVec2::new(0.35, 0.10)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            },
            InternalLine {
                id: "v_line".into(),
                points: vec![DVec2::new(0.20, 0.04), DVec2::new(0.20, 0.16)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            },
        ]);
        assert_eq!(p_cross.domain_validation_kind().unwrap(), "arranged");
        let built_cross = p_cross
            .build(&mat)
            .unwrap_or_else(|e| panic!("V-slit {width_mm} mm crossing failed: {e}"));
        let cross_verts = built_cross.mesh.uv.len();
        eprintln!(
            "SLIT_TABLE v_slit_cross width_mm={width_mm}: verts={cross_verts} tris={} min_edge_mm={:.4}",
            built_cross.mesh.triangles.len(),
            min_edge_m(&built_cross.mesh) * 1e3
        );
        if cross_verts > max_allowed_verts {
            overrefined.push(format!(
                "v_slit_cross {width_mm} mm: verts={cross_verts} > {max_allowed_verts}"
            ));
        }
        // Order & reversal invariance on the arranged slit mesh.
        let p_cross_rev = slit_poly(vec![
            InternalLine {
                id: "v_line".into(),
                points: vec![DVec2::new(0.20, 0.16), DVec2::new(0.20, 0.04)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            },
            InternalLine {
                id: "h_line".into(),
                points: vec![DVec2::new(0.35, 0.10), DVec2::new(0.05, 0.10)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            },
        ]);
        let built_cross_rev = p_cross_rev.build(&mat).unwrap();
        assert_eq!(built_cross.mesh.uv.len(), built_cross_rev.mesh.uv.len());
        for (a, b) in built_cross.mesh.uv.iter().zip(&built_cross_rev.mesh.uv) {
            assert_eq!(a.x.to_bits(), b.x.to_bits());
            assert_eq!(a.y.to_bits(), b.y.to_bits());
        }
        assert_eq!(
            built_cross.mesh.triangles.len(),
            built_cross_rev.mesh.triangles.len()
        );
        for (a, b) in built_cross
            .mesh
            .triangles
            .iter()
            .zip(&built_cross_rev.mesh.triangles)
        {
            assert_eq!(a.vertices, b.vertices);
        }
    }

    // 2. Narrow slot-shaped clockwise Hole (120 mm tall x width {0.2, 1.0, 3.0, 10.0} mm)
    //    with an outline-touching horizontal line below it (arrangement path).
    for width_mm in [0.2_f64, 1.0, 3.0, 10.0] {
        let half_w = 0.5 * width_mm * 1e-3;
        let mut p_hole = rect_poly(0.40, 0.30, ms.clone());
        p_hole.holes.push(Hole {
            points: vec![
                DVec2::new(0.20 - half_w, 0.16),
                DVec2::new(0.20 - half_w, 0.28),
                DVec2::new(0.20 + half_w, 0.28),
                DVec2::new(0.20 + half_w, 0.16),
            ],
            edges: vec![
                "slot_l".into(),
                "slot_t".into(),
                "slot_r".into(),
                "slot_b".into(),
            ],
        });
        p_hole.lines.push(InternalLine {
            id: "guide".into(),
            points: vec![DVec2::new(0.0, 0.10), DVec2::new(0.40, 0.10)],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        });
        assert_eq!(p_hole.domain_validation_kind().unwrap(), "arranged");
        let built = p_hole
            .build(&mat)
            .unwrap_or_else(|e| panic!("slot hole {width_mm} mm arranged failed: {e}"));
        let verts = built.mesh.uv.len();
        eprintln!(
            "SLIT_TABLE slot_hole width_mm={width_mm}: verts={verts} tris={} min_edge_mm={:.4}",
            built.mesh.triangles.len(),
            min_edge_m(&built.mesh) * 1e3
        );
        if verts > max_allowed_verts {
            overrefined.push(format!(
                "slot_hole {width_mm} mm: verts={verts} > {max_allowed_verts}"
            ));
        }
        let total_area: f64 = built.mesh.triangles.iter().map(|t| t.area).sum();
        let expected_area = 0.40 * 0.30 - (width_mm * 1e-3) * 0.12;
        assert!(
            (total_area - expected_area).abs() < 1e-9,
            "slot hole {width_mm} mm area mismatch: {total_area} vs {expected_area}"
        );
        let q = meshing::quality(&built.mesh.triangles, &ms);
        assert!(
            q.max_metric_triangle_area <= 3.0_f64.sqrt() / 4.0 * (1.0 + 1e-6),
            "slot hole {width_mm} mm exceeded max metric area: {}",
            q.max_metric_triangle_area
        );
        assert!(
            q.min_metric_angle_degrees >= 24.9,
            "slot hole {width_mm} mm material min metric angle dropped below 25°: {:.2}°",
            q.min_metric_angle_degrees
        );
        for name in ["slot_l", "slot_t", "slot_r", "slot_b", "guide"] {
            assert!(
                built.boundaries.get(name).is_some_and(|c| c.len() >= 2),
                "slot hole {width_mm} mm missing boundary {name}"
            );
        }
        let x: Vec<DVec3> = built.mesh.uv.iter().map(|p| p.extend(0.0)).collect();
        let tris: Vec<[usize; 3]> = built.mesh.triangles.iter().map(|t| t.vertices).collect();
        OgcWorld::new(&x, tris, x.len(), std::iter::empty::<[usize; 2]>())
            .unwrap_or_else(|e| panic!("slot hole {width_mm} mm OgcWorld::new failed: {e}"));
    }

    assert!(
        overrefined.is_empty(),
        "empty space outside cloth or inside holes drove refinement:\n{}",
        overrefined.join("\n")
    );
}

#[test]
fn legacy_fallback_near_outline_rounding_point_does_not_panic_spade() {
    let poly: PolygonPattern = serde_json::from_str(
        r#"{"points": [[0.009768151027767616, 0.1613648095684813], [-0.17340991738952244, 0.10560508341223446], [-0.13795693444935916, -0.02415955815842538], [-0.16664118135131134, -0.14314799402119563], [0.034915180283403936, -0.13538085316509474], [0.12148370863705303, -0.13847852874844915], [0.14114148461839301, 0.024415966490346663], [0.10229236221711432, 0.15853823987250779]], "edges": ["e0", "e1", "e2", "e3", "e4", "e5", "e6", "e7"], "subdivisions": 0, "meshing": {"target_edge_m": 0.025, "anisotropy": 1.0, "axis_degrees": 0.0, "min_angle_degrees": 25.0, "max_vertices": 20000}, "lines": [{"id": "L0", "points": [[-0.16347930736419705, -0.13003185953079335], [-0.005820865569519076, 0.016231091035554552]], "tangents": [[0.0, 0.0], [0.0, 0.0]]}]}"#,
    )
    .expect("item 1 polygon json parses");

    // 1. validate_geometry
    let outer = poly
        .validate_geometry()
        .expect("validate_geometry must succeed without panicking");
    // 2. grading::apply::check
    fashioncraft::garment::grading::apply::check(&poly)
        .expect("grading::apply::check must succeed without panicking");
    // 3. meshing::triangulate_domain
    let contour = meshing::triangulate_domain(
        &outer,
        &poly.edges,
        &poly.holes,
        &poly.lines,
        &poly.meshing_settings(),
    )
    .expect("triangulate_domain must fall back to arrangement without panicking");
    assert!(!contour.faces.is_empty());
    assert!(contour.boundaries.get("L0").is_some_and(|c| c.len() >= 2));

    // 4. PolygonPattern::build (plus manifold, area, and OGC sanity)
    let built = poly
        .build(&Material::default())
        .expect("build must fall back to arrangement without panicking");
    assert_manifold_and_ccw(&built.mesh);
    let total_area: f64 = built.mesh.triangles.iter().map(|t| t.area).sum();
    let expected_area = fashioncraft::garment::domain::area(&outer);
    assert!(
        (total_area - expected_area).abs() < 1e-10,
        "area mismatch: {total_area} vs {expected_area}"
    );
    assert!(built.boundaries.get("L0").is_some_and(|c| c.len() >= 2));
    let x: Vec<DVec3> = built.mesh.uv.iter().map(|p| p.extend(0.0)).collect();
    let tris: Vec<[usize; 3]> = built.mesh.triangles.iter().map(|t| t.vertices).collect();
    OgcWorld::new(&x, tris, x.len(), std::iter::empty::<[usize; 2]>())
        .expect("OgcWorld::new accepts arrangement fallback mesh");
}

#[test]
fn degenerate_triangle_error_names_incident_lines() {
    let poly: PolygonPattern = serde_json::from_str(
        r#"{"points": [[0.10096479774108946, -0.11660887746695513], [0.1121623964498919, 0.07560455428372065], [-0.04112350452746238, 0.1877426080633806], [-0.17208811861032428, -0.004922261973849216], [-0.073742032687786, -0.13057524224193245]], "edges": ["e0", "e1", "e2", "e3", "e4"], "subdivisions": 0, "meshing": {"target_edge_m": 0.025, "anisotropy": 1.0, "axis_degrees": 0.0, "min_angle_degrees": 25.0, "max_vertices": 20000}, "lines": [{"id": "L1", "points": [[-0.0031352982662383737, 0.009724064545985534], [-0.12494782470414746, 0.0644268416947492]], "tangents": [[0.0, 0.0], [0.0, 0.0]]}, {"id": "L2", "points": [[-0.02874672895683927, 0.06107369927092588], [-0.028609437240985816, 0.015763630871715336]], "tangents": [[0.0, 0.0], [0.0, 0.0]]}, {"id": "L3", "points": [[-0.10364256888463874, 0.09576946330533534], [-0.007946462014180925, 0.0006109586121301085]], "tangents": [[0.0, 0.0], [0.0, 0.0]]}]}"#,
    )
    .expect("item 2 polygon json parses");

    let build_err = poly
        .build(&Material::default())
        .err()
        .expect("near-concurrent triple crossing must refuse degenerate triangle");
    assert!(
        build_err.contains("Degenerate polygon triangle"),
        "unexpected error: {build_err}"
    );
    let named_lines = ["L1", "L2", "L3"]
        .into_iter()
        .filter(|name| build_err.contains(name))
        .count();
    assert!(
        named_lines >= 2,
        "degenerate triangle error must name the incident lines (got {build_err})"
    );

    let outer = poly.outer_points().expect("outer_points");
    let tri_err = meshing::triangulate_domain(
        &outer,
        &poly.edges,
        &poly.holes,
        &poly.lines,
        &poly.meshing_settings(),
    )
    .err()
    .expect("triangulate_domain must also refuse degenerate triangle");
    assert_eq!(tri_err, build_err);
}

#[test]
fn legacy_refine_matches_spade_on_recoverable_degenerate_initial_face() {
    // Panel whose initial legacy CDT contains a face with a non-finite f64 circumcenter, yet
    // Spade 2.15.1's `refine` recovers without panicking because earlier encroachment/insertions
    // replace that face before its circumcenter is ever inserted. Must mesh bit-identically to
    // the legacy pipeline (and 71da698) instead of triggering a premature arrangement fallback.
    let poly: PolygonPattern = serde_json::from_str(
        r#"{"points": [[0.09062563677839851, -0.1669485742875779], [0.13111256559812887, -0.05293718577786002], [0.09673276105464033, 0.0866851543933898], [0.030145992268127517, 0.18748328173019313], [-0.07513517533788708, 0.10700649924081769], [-0.17701821988816493, 0.016337879812316748], [-0.08807224809189253, -0.07771159622832863], [-0.05621985362197285, -0.14710568533088245]], "edges": ["e0", "e1", "e2", "e3", "e4", "e5", "e6", "e7"], "subdivisions": 0, "meshing": {"target_edge_m": 0.025, "anisotropy": 1.0, "axis_degrees": 0.0, "min_angle_degrees": 25.0, "max_vertices": 20000}, "holes": [{"points": [[0.007928220361994486, -0.06934404295779843], [0.007928220361994486, -0.0308251016147483], [0.04644716170504462, -0.0308251016147483], [0.04644716170504462, -0.06934404295779843]], "edges": ["h0", "h1", "h2", "h3"]}], "lines": [{"id": "L0", "points": [[-0.05386775308593364, 0.12325699466007917], [-0.11964399897465439, 0.06739683102423005]], "tangents": [[0.0, 0.0], [0.0, 0.0]]}]}"#,
    )
    .expect("recoverable degenerate-face panel json parses");

    assert_eq!(
        poly.domain_validation_kind().as_deref(),
        Ok("legacy_disjoint_with_fallback")
    );

    let outer = poly
        .validate_geometry()
        .expect("validate_geometry must succeed");
    fashioncraft::garment::grading::apply::check(&poly).expect("grading::apply::check");
    let contour = meshing::triangulate_domain(
        &outer,
        &poly.edges,
        &poly.holes,
        &poly.lines,
        &poly.meshing_settings(),
    )
    .expect("triangulate_domain must succeed on legacy path");

    let mat = Material::default();
    let built = poly
        .build(&mat)
        .expect("PolygonPattern::build must succeed");
    let legacy = poly
        .build_legacy_direct(&mat)
        .expect("build_legacy_direct must succeed");

    // Same-run bit-identity against the direct legacy pipeline on every platform.
    assert_eq!(built.mesh.uv.len(), legacy.mesh.uv.len());
    for (a, b) in built.mesh.uv.iter().zip(legacy.mesh.uv.iter()) {
        assert_eq!(a.x.to_bits(), b.x.to_bits());
        assert_eq!(a.y.to_bits(), b.y.to_bits());
    }
    assert_eq!(built.mesh.triangles.len(), legacy.mesh.triangles.len());
    for (a, b) in built
        .mesh
        .triangles
        .iter()
        .zip(legacy.mesh.triangles.iter())
    {
        assert_eq!(a.vertices, b.vertices);
    }
    assert_eq!(built.boundaries, legacy.boundaries);
    assert_eq!(contour.faces.len(), built.mesh.triangles.len());
    assert_eq!(contour.boundaries, built.boundaries);
    assert!(built.junction_vertices.is_empty());

    assert_manifold_and_ccw(&built.mesh);
    let total_area: f64 = built.mesh.triangles.iter().map(|t| t.area).sum();
    let hole_area: f64 = poly
        .holes
        .iter()
        .map(|h| fashioncraft::garment::domain::area(&h.points).abs())
        .sum();
    let expected_area = fashioncraft::garment::domain::area(&outer) - hole_area;
    assert!(
        (total_area - expected_area).abs() < 1e-10,
        "area mismatch: {total_area} vs {expected_area}"
    );
    for key in [
        "e0", "e1", "e2", "e3", "e4", "e5", "e6", "e7", "h0", "h1", "h2", "h3", "L0",
    ] {
        assert!(
            built.boundaries.get(key).is_some_and(|c| c.len() >= 2),
            "missing boundary chain '{key}'"
        );
    }
    let x: Vec<DVec3> = built.mesh.uv.iter().map(|p| p.extend(0.0)).collect();
    let tris: Vec<[usize; 3]> = built.mesh.triangles.iter().map(|t| t.vertices).collect();
    OgcWorld::new(&x, tris, x.len(), std::iter::empty::<[usize; 2]>())
        .expect("OgcWorld::new accepts legacy mesh");

    // Exact counts verified identically on macOS and Linux x86-64 (asserted unconditionally).
    assert_eq!(built.mesh.uv.len(), 1014);
    assert_eq!(built.mesh.triangles.len(), 1749);
    assert_eq!(built.boundaries["L0"].len(), 206);
    assert_eq!(built.boundaries["e3"].len(), 96);
    assert_eq!(built.boundaries["e4"].len(), 140);
}

#[test]
fn m1_three_feature_near_coincidence_converges_order_and_direction_independently() {
    use fashioncraft::garment::domain::InternalLine;

    // Minimal M1 reproducer (`0.24 x 0.30 m` rectangle, MirrorAxis::Y + zero-gap offset + perp + zig2).
    let base_rect = |lines: Vec<InternalLine>| PolygonPattern {
        points: vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.24, 0.0),
            DVec2::new(0.24, 0.30),
            DVec2::new(0.0, 0.30),
        ],
        edges: vec!["e_y0".into(), "e_xw".into(), "e_yh".into(), "e_x0".into()],
        curves: BTreeMap::new(),
        subdivisions: 0,
        meshing: Some(MeshingSettings::default()),
        holes: vec![],
        lines,
        notches: BTreeMap::new(),
        seam_allowances: BTreeMap::new(),
        corner_treatments: BTreeMap::new(),
        target_lengths: BTreeMap::new(),
    };

    let mk_line = |id: &str, a: DVec2, b: DVec2, rev: bool| {
        let pts = if rev { vec![b, a] } else { vec![a, b] };
        InternalLine {
            id: id.into(),
            points: pts,
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        }
    };

    let raw_lines = [
        ("off", DVec2::new(0.0, 0.04), DVec2::new(0.24, 0.04)),
        (
            "perp",
            DVec2::new(0.24_f64 - 0.10_f64, 0.0),
            DVec2::new(0.24_f64 - 0.10_f64, 0.30),
        ),
        (
            "zig2",
            DVec2::new(0.08, 0.02),
            DVec2::new(0.14, 0.30_f64 - 0.26_f64),
        ),
    ];

    let perms = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    type UvBits = Vec<(u64, u64)>;
    type MeshSnap = (UvBits, Vec<[usize; 3]>);
    type FullSnap = (UvBits, Vec<[usize; 3]>, BTreeMap<String, Vec<usize>>);

    let mat = Material::default();
    let mut reference: Option<FullSnap> = None;

    // All 48 permutations and endpoint reversals of the reproducer must mesh bit-identically.
    for perm in perms {
        for rev_mask in 0u8..8 {
            let lines: Vec<InternalLine> = perm
                .iter()
                .enumerate()
                .map(|(k, &idx)| {
                    let (id, a, b) = raw_lines[idx];
                    mk_line(id, a, b, ((rev_mask >> k) & 1) != 0)
                })
                .collect();
            let poly = base_rect(lines);
            let built = poly
                .build(&mat)
                .unwrap_or_else(|e| panic!("perm={perm:?} rev={rev_mask}: {e}"));
            assert_manifold_and_ccw(&built.mesh);
            let x: Vec<DVec3> = built.mesh.uv.iter().map(|p| p.extend(0.0)).collect();
            let tris: Vec<[usize; 3]> = built.mesh.triangles.iter().map(|t| t.vertices).collect();
            OgcWorld::new(&x, tris.clone(), x.len(), std::iter::empty::<[usize; 2]>())
                .expect("OgcWorld::new accepts M1 reproducer mesh");

            let uv_bits: Vec<(u64, u64)> = built
                .mesh
                .uv
                .iter()
                .map(|p| (p.x.to_bits(), p.y.to_bits()))
                .collect();
            // Normalize boundary chains under reversal for direction-invariance check.
            let mut norm_bounds: BTreeMap<String, Vec<usize>> = BTreeMap::new();
            for (k, v) in &built.boundaries {
                let mut r = v.clone();
                r.reverse();
                norm_bounds.insert(k.clone(), v.clone().min(r));
            }
            match &reference {
                None => reference = Some((uv_bits, tris, norm_bounds)),
                Some((r_uv, r_tris, r_bounds)) => {
                    assert_eq!(
                        &uv_bits, r_uv,
                        "UV mismatch for perm={perm:?} rev={rev_mask}"
                    );
                    assert_eq!(
                        &tris, r_tris,
                        "tri mismatch for perm={perm:?} rev={rev_mask}"
                    );
                    assert_eq!(
                        &norm_bounds, r_bounds,
                        "boundary mismatch for perm={perm:?} rev={rev_mask}"
                    );
                }
            }
        }
    }

    // Exact `|dx| == |dy|` tie (1e-16 m in both axes) must also be permutation- and reversal-invariant.
    let tie_lines = [
        ("off", DVec2::new(0.0, 0.04), DVec2::new(0.24, 0.04)),
        ("perp", DVec2::new(0.14, 0.0), DVec2::new(0.14, 0.30)),
        (
            "zig2",
            DVec2::new(0.08, 0.02),
            DVec2::new(0.14 + 1e-16, 0.04 - 1e-16),
        ),
    ];
    let mut tie_ref: Option<MeshSnap> = None;
    for perm in perms {
        for rev_mask in 0u8..8 {
            let lines: Vec<InternalLine> = perm
                .iter()
                .enumerate()
                .map(|(k, &idx)| {
                    let (id, a, b) = tie_lines[idx];
                    mk_line(id, a, b, ((rev_mask >> k) & 1) != 0)
                })
                .collect();
            let built = base_rect(lines)
                .build(&mat)
                .unwrap_or_else(|e| panic!("tie perm={perm:?} rev={rev_mask}: {e}"));
            let uv_bits: Vec<(u64, u64)> = built
                .mesh
                .uv
                .iter()
                .map(|p| (p.x.to_bits(), p.y.to_bits()))
                .collect();
            let tris: Vec<[usize; 3]> = built.mesh.triangles.iter().map(|t| t.vertices).collect();
            match &tie_ref {
                None => tie_ref = Some((uv_bits, tris)),
                Some((r_uv, r_tris)) => {
                    assert_eq!(
                        &uv_bits, r_uv,
                        "tie UV mismatch perm={perm:?} rev={rev_mask}"
                    );
                    assert_eq!(
                        &tris, r_tris,
                        "tie tri mismatch perm={perm:?} rev={rev_mask}"
                    );
                }
            }
        }
    }

    // Range sweep `1e-17..1e-11 m` (including `1e-15..1e-12 m`): every case must either mesh
    // cleanly (passing OGC) OR return a clear error naming the incident lines (never non-convergence).
    for &(dx, dy) in &[
        (1e-17, 1e-17),
        (5e-16, 2e-16),
        (9e-16, 5e-16),
        (1.5e-15, 5e-16),
        (5e-15, 5e-15),
        (5e-14, 2e-14),
        (5e-13, 5e-13),
        (9e-13, 3e-13),
        (1.5e-12, 5e-13),
        (5e-12, 5e-12),
        (1e-11, 2e-12),
    ] {
        let poly = base_rect(vec![
            mk_line("off", DVec2::new(0.0, 0.04), DVec2::new(0.24, 0.04), false),
            mk_line(
                "perp",
                DVec2::new(0.14 - dx, 0.0),
                DVec2::new(0.14 - dx, 0.30),
                false,
            ),
            mk_line(
                "zig2",
                DVec2::new(0.08, 0.02),
                DVec2::new(0.14, 0.04 - dy),
                false,
            ),
        ]);
        match poly.build(&mat) {
            Ok(built) => {
                assert_manifold_and_ccw(&built.mesh);
                let x: Vec<DVec3> = built.mesh.uv.iter().map(|p| p.extend(0.0)).collect();
                let tris: Vec<[usize; 3]> =
                    built.mesh.triangles.iter().map(|t| t.vertices).collect();
                OgcWorld::new(&x, tris, x.len(), std::iter::empty::<[usize; 2]>())
                    .unwrap_or_else(|e| panic!("OGC failed for ({dx:e}, {dy:e}): {e:?}"));
            }
            Err(err) => {
                assert!(
                    !err.contains("failed to converge"),
                    "unexpected non-convergence for ({dx:e}, {dy:e}): {err}"
                );
                assert!(
                    err.contains("Degenerate polygon triangle"),
                    "unexpected error for ({dx:e}, {dy:e}): {err}"
                );
                let named = ["off", "perp", "zig2"]
                    .into_iter()
                    .filter(|n| err.contains(n))
                    .count();
                assert!(
                    named >= 2,
                    "error for ({dx:e}, {dy:e}) must name incident lines: {err}"
                );
            }
        }
    }

    // Seeded random near-coincident triples (`1e-17..1e-12 m` in both axes and rotated frames):
    // all 6 line permutations x 8 endpoint reversals must yield identical outcome and bit-identical mesh.
    let mut seed: u64 = 0x5EED_0001_B402_0001;
    let mut next_f64 = || -> f64 {
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 * (1.0 / ((1u64 << 53) as f64))
    };
    for case_idx in 0..16 {
        let cx = 0.08 + 0.08 * next_f64();
        let cy = 0.08 + 0.14 * next_f64();
        let dx =
            if next_f64() < 0.5 { 1.0 } else { -1.0 } * 10.0_f64.powf(-17.0 + 4.5 * next_f64());
        let dy =
            if next_f64() < 0.5 { 1.0 } else { -1.0 } * 10.0_f64.powf(-17.0 + 4.5 * next_f64());
        let th1 = (next_f64() - 0.5) * 1.2;
        let th2 = th1 + 0.4 + 1.8 * next_f64();
        let th3 = th1 + 0.3 + 2.0 * next_f64();
        let c = DVec2::new(cx, cy);
        let d1 = DVec2::new(th1.cos(), th1.sin());
        let d2 = DVec2::new(th2.cos(), th2.sin());
        let d3 = DVec2::new(th3.cos(), th3.sin());
        let r = 0.04;
        let c2 = c + DVec2::new(dx, 0.0);
        let end3 = c + DVec2::new(0.0, dy);
        let triple = [
            ("L0", c - d1 * r, c + d1 * r),
            ("L1", c2 - d2 * r, c2 + d2 * r),
            ("L2", end3 - d3 * r, end3),
        ];

        let mut case_ref: Option<Result<MeshSnap, String>> = None;
        for perm in perms {
            for rev_mask in 0u8..8 {
                let lines: Vec<InternalLine> = perm
                    .iter()
                    .enumerate()
                    .map(|(k, &idx)| {
                        let (id, a, b) = triple[idx];
                        mk_line(id, a, b, ((rev_mask >> k) & 1) != 0)
                    })
                    .collect();
                let res = base_rect(lines).build(&mat).map(|built| {
                    let uv: Vec<(u64, u64)> = built
                        .mesh
                        .uv
                        .iter()
                        .map(|p| (p.x.to_bits(), p.y.to_bits()))
                        .collect();
                    let tris: Vec<[usize; 3]> =
                        built.mesh.triangles.iter().map(|t| t.vertices).collect();
                    (uv, tris)
                });
                if let Err(ref e) = res {
                    assert!(
                        !e.contains("failed to converge"),
                        "case {case_idx} perm={perm:?} rev={rev_mask}: {e}"
                    );
                }
                match &case_ref {
                    None => case_ref = Some(res),
                    Some(expected) => assert_eq!(
                        &res, expected,
                        "order/direction mismatch on random triple {case_idx} perm={perm:?} rev={rev_mask}"
                    ),
                }
            }
        }
    }
}

#[test]
fn fix3_curved_edge_split_1152_cases_and_other_commands_keep_touching_lines() {
    use fashioncraft::authoring::{self, Command, History, SpreadSide};
    use fashioncraft::garment::curves::FLATNESS_M;
    use fashioncraft::garment::grading::{
        Grading, PanelRules, Rule as GradeRule, apply::grade_polygon,
    };
    use fashioncraft::garment::seam::{BoundaryRef, SeamSpec};
    use fashioncraft::garment::shapes::MirrorAxis;
    use fashioncraft::garment::template::GarmentTemplate;

    let dist_to_outline = |p: &PolygonPattern, q: DVec2| -> f64 {
        let o = p.outer_points().expect("outer_points");
        (0..o.len())
            .map(|i| {
                let (a, b) = (o[i], o[(i + 1) % o.len()]);
                let d = b - a;
                let s = ((q - a).dot(d) / d.length_squared().max(1e-30)).clamp(0., 1.);
                q.distance(a + d * s)
            })
            .fold(f64::MAX, f64::min)
    };

    let arclength_on_edges = |p: &PolygonPattern, edge_names: &[&str], q: DVec2| -> f64 {
        let mut acc = 0.0;
        let mut best_d = f64::MAX;
        let mut best_s = 0.0;
        for &en in edge_names {
            let idx = p.edges.iter().position(|e| e == en).expect("edge");
            let pts = p.edge_points(idx).expect("edge_points");
            for pair in pts.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let d = b - a;
                let len = d.length();
                if len > 0.0 {
                    let s = ((q - a).dot(d) / (len * len)).clamp(0., 1.);
                    let dist = q.distance(a + d * s);
                    if dist < best_d {
                        best_d = dist;
                        best_s = acc + s * len;
                    }
                    acc += len;
                }
            }
        }
        best_s
    };

    // 1. Exact Mac 1,152-split sweep: 0 refused, all still touching within 1e-9 m at the same
    //    arclength within FLATNESS_M, preserving junction_vertices.
    let mut split_count = 0usize;
    let mut worst_dist = 0.0_f64;
    let mut worst_arc_err = 0.0_f64;
    for depth in [0.01, 0.03, 0.06, 0.09] {
        let mut base = GarmentTemplate::two_panel_demo();
        base.version = 2;
        base.panels.clear();
        base.seams.clear();
        let fabric = base.fabrics[0].id.clone();
        let pts = vec![
            DVec2::ZERO,
            DVec2::new(0.3, 0.),
            DVec2::new(0.3, 0.3),
            DVec2::new(0., 0.3),
        ];
        base = authoring::apply(
            &base,
            Command::Polygon {
                points: pts,
                tangents: vec![],
                meshing: MeshingSettings::default(),
                fabric,
                replace: false,
            },
        )
        .expect("polygon")
        .template;
        let id = base.panels[0].id.clone();
        let e = {
            let p = base.panels[0].polygon.as_mut().unwrap();
            let e = p.edges[0].clone();
            let (a, b) = (p.points[0], p.points[1]);
            let inw = (p.points[2] - b).normalize();
            p.curves.insert(
                e.clone(),
                [a.lerp(b, 0.25) + inw * depth, a.lerp(b, 0.75) + inw * depth],
            );
            e
        };
        let el = authoring::edge_length(base.panels[0].polygon.as_ref().unwrap(), &e).unwrap();

        for pos in 1..20 {
            let expected_s = el * pos as f64 / 20.0;
            let Ok(t1) = authoring::apply(
                &base,
                Command::PerpendicularLine {
                    panel: id.clone(),
                    path: e.clone(),
                    at_m: expected_s,
                    angle_degrees: 90.0,
                    length_m: Some(0.08),
                    reverse: false,
                },
            ) else {
                continue;
            };
            let j1 = t1.garment.junction_vertices.len();

            for cut in 1..20 {
                if pos == cut {
                    continue;
                }
                split_count += 1;
                let res = authoring::apply(
                    &t1.template,
                    Command::SplitBoundary {
                        panel: id.clone(),
                        edge: e.clone(),
                        at_m: el * cut as f64 / 20.0,
                    },
                )
                .unwrap_or_else(|err| {
                    panic!("split refused at depth={depth} pos={pos} cut={cut}: {err}")
                });
                let poly = res.template.panels[0].polygon.as_ref().unwrap();
                let q = poly.lines[0].points[0];
                let d = dist_to_outline(poly, q);
                worst_dist = worst_dist.max(d);
                assert!(
                    d < 1e-9,
                    "depth={depth} pos={pos} cut={cut}: line detached by {d:e} m"
                );
                let second_edge = &poly.edges[1];
                let new_s = arclength_on_edges(poly, &[e.as_str(), second_edge.as_str()], q);
                let arc_err = (new_s - expected_s).abs();
                worst_arc_err = worst_arc_err.max(arc_err);
                assert!(
                    arc_err <= FLATNESS_M,
                    "depth={depth} pos={pos} cut={cut}: arclength shifted by {arc_err:e} m"
                );
                assert!(
                    res.garment.junction_vertices.len() >= j1,
                    "depth={depth} pos={pos} cut={cut}: junction lost ({j1} -> {})",
                    res.garment.junction_vertices.len()
                );
            }
        }
    }
    assert_eq!(split_count, 1152);
    assert!(worst_dist < 1e-9);
    assert!(worst_arc_err <= FLATNESS_M);

    // Helper: single 0.30 x 0.30 m curved-bottom panel with depth = 0.06 m on edge 0.
    let make_curved_panel = |depth: f64| -> (GarmentTemplate, String, String) {
        let mut t = GarmentTemplate::two_panel_demo();
        t.version = 2;
        t.panels.clear();
        t.seams.clear();
        let fabric = t.fabrics[0].id.clone();
        t = authoring::apply(
            &t,
            Command::Polygon {
                points: vec![
                    DVec2::ZERO,
                    DVec2::new(0.30, 0.0),
                    DVec2::new(0.30, 0.30),
                    DVec2::new(0.0, 0.30),
                ],
                tangents: vec![],
                meshing: MeshingSettings::default(),
                fabric,
                replace: false,
            },
        )
        .unwrap()
        .template;
        let id = t.panels[0].id.clone();
        let e = {
            let p = t.panels[0].polygon.as_mut().unwrap();
            let e = p.edges[0].clone();
            let (a, b) = (p.points[0], p.points[1]);
            let inw = (p.points[2] - b).normalize();
            p.curves.insert(
                e.clone(),
                [a.lerp(b, 0.25) + inw * depth, a.lerp(b, 0.75) + inw * depth],
            );
            e
        };
        (t, id, e)
    };

    // 2. Both halves + untouched interior line + sewn handle nudge + grading + single undo step.
    {
        let (mut t, id, e) = make_curved_panel(0.06);
        let el = authoring::edge_length(t.panels[0].polygon.as_ref().unwrap(), &e).unwrap();
        // Add lines on left half (25%), right half (75%), and an interior untouched line.
        t = authoring::apply(
            &t,
            Command::PerpendicularLine {
                panel: id.clone(),
                path: e.clone(),
                at_m: el * 0.25,
                angle_degrees: 90.0,
                length_m: Some(0.06),
                reverse: false,
            },
        )
        .unwrap()
        .template;
        t = authoring::apply(
            &t,
            Command::PerpendicularLine {
                panel: id.clone(),
                path: e.clone(),
                at_m: el * 0.75,
                angle_degrees: 90.0,
                length_m: Some(0.06),
                reverse: false,
            },
        )
        .unwrap()
        .template;
        t = authoring::apply(
            &t,
            Command::InternalLine {
                panel: id.clone(),
                points: vec![DVec2::new(0.10, 0.20), DVec2::new(0.20, 0.20)],
                tangents: vec![DVec2::ZERO; 2],
            },
        )
        .unwrap()
        .template;
        let interior_pts_before = t.panels[0].polygon.as_ref().unwrap().lines[2]
            .points
            .clone();

        // Add a second panel sewn to curved edge `e` so `match_split_length` nudges a handle!
        let fabric = t.fabrics[0].id.clone();
        t = authoring::apply(
            &t,
            Command::Polygon {
                points: vec![
                    DVec2::ZERO,
                    DVec2::new(el, 0.0),
                    DVec2::new(el, 0.20),
                    DVec2::new(0.0, 0.20),
                ],
                tangents: vec![],
                meshing: MeshingSettings::default(),
                fabric,
                replace: false,
            },
        )
        .unwrap()
        .template;
        let p2_id = t.panels[1].id.clone();
        let p2_e0 = t.panels[1].polygon.as_ref().unwrap().edges[0].clone();
        t.seams.push(SeamSpec {
            id: "sew_curved".into(),
            a: BoundaryRef {
                panel: id.clone(),
                edge: Some(e.clone()),
                side: fashioncraft::garment::seam::Side::Top,
                range: [0.0, 1.0],
                reversed: false,
            },
            b: BoundaryRef {
                panel: p2_id.clone(),
                edge: Some(p2_e0),
                side: fashioncraft::garment::seam::Side::Top,
                range: [0.0, 1.0],
                reversed: false,
            },
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: fashioncraft::garment::seam::DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });

        // Attach grading (S/M/L) with both point rule and curve-bump rule on the curved edge.
        let mut gr = Grading::new("body", &["S", "M", "L"], 1).unwrap();
        let group_id = gr.groups[0].id.clone();
        gr.assign(std::slice::from_ref(&id), &group_id).unwrap();
        let mut rules = PanelRules::default();
        let e1 = t.panels[0].polygon.as_ref().unwrap().edges[1].clone();
        rules.points.insert(
            e1,
            GradeRule {
                deltas: BTreeMap::new(),
                step: Some(DVec2::new(0.02, 0.0)),
            },
        );
        rules.curves.insert(
            e.clone(),
            GradeRule {
                deltas: BTreeMap::new(),
                step: Some(DVec2::new(0.0, 0.01)),
            },
        );
        gr.panels.insert(id.clone(), rules);
        t.grading = Some(gr);

        // Execute split in a single History transaction and check undo.
        let mut hist = History::default();
        let edit = authoring::apply(
            &t,
            Command::SplitBoundary {
                panel: id.clone(),
                edge: e.clone(),
                at_m: el * 0.50,
            },
        )
        .expect("sewn graded curved split must succeed");
        hist.record(t.clone());
        let poly = edit.template.panels[0].polygon.as_ref().unwrap();
        assert!(dist_to_outline(poly, poly.lines[0].points[0]) < 1e-9);
        assert!(dist_to_outline(poly, poly.lines[1].points[0]) < 1e-9);
        // Untouched interior line must not move bit-for-bit.
        assert_eq!(poly.lines[2].points, interior_pts_before);
        // Graded sizes S, M, L must all compile with both lines still touching.
        let gr_after = edit.template.grading.as_ref().unwrap();
        let grp_after = &gr_after.groups[0];
        let rules_after = gr_after.panels.get(&id);
        for sz in &grp_after.sizes {
            let gp = grade_polygon(poly, rules_after, grp_after, &sz.id)
                .unwrap_or_else(|err| panic!("grade {}: {err}", sz.name));
            assert!(
                gp.problem.is_none(),
                "grade {} problem: {:?}",
                sz.name,
                gp.problem
            );
            assert!(dist_to_outline(&gp.polygon, gp.polygon.lines[0].points[0]) < 1e-9);
            assert!(dist_to_outline(&gp.polygon, gp.polygon.lines[1].points[0]) < 1e-9);
            gp.polygon
                .build(&Material::default())
                .unwrap_or_else(|err| panic!("build {}: {err}", sz.name));
        }
        // Single undo restores pre-split template bit-identically.
        let undone = hist.restore(&edit.template, false).expect("undo");
        assert_eq!(
            serde_json::to_string(&undone.template).unwrap(),
            serde_json::to_string(&t).unwrap()
        );

        // Also test CutAndExtend extending a second line onto `e` while existing line stays attached.
        let (mut tc, idc, ec) = make_curved_panel(0.06);
        let elc = authoring::edge_length(tc.panels[0].polygon.as_ref().unwrap(), &ec).unwrap();
        tc = authoring::apply(
            &tc,
            Command::PerpendicularLine {
                panel: idc.clone(),
                path: ec.clone(),
                at_m: elc * 0.25,
                angle_degrees: 90.0,
                length_m: Some(0.06),
                reverse: false,
            },
        )
        .unwrap()
        .template;
        tc = authoring::apply(
            &tc,
            Command::InternalLine {
                panel: idc.clone(),
                points: vec![DVec2::new(0.20, 0.14), DVec2::new(0.20, 0.22)],
                tangents: vec![DVec2::ZERO; 2],
            },
        )
        .unwrap()
        .template;
        let l2_id = tc.panels[0].polygon.as_ref().unwrap().lines[1].id.clone();
        let ext_pt = fashioncraft::garment::lines2d::extended_end(
            tc.panels[0].polygon.as_ref().unwrap(),
            &l2_id,
            true,
        )
        .unwrap();
        let cut_s = arclength_on_edges(
            tc.panels[0].polygon.as_ref().unwrap(),
            &[ec.as_str()],
            ext_pt,
        );
        let ce = authoring::apply(
            &tc,
            Command::CutAndExtend {
                panel: idc.clone(),
                line: l2_id,
                at_start: true,
                edge: ec.clone(),
                at_m: cut_s,
            },
        )
        .expect("CutAndExtend keeps other lines on curved edge attached");
        let pce = ce.template.panels[0].polygon.as_ref().unwrap();
        assert!(dist_to_outline(pce, pce.lines[0].points[0]) < 1e-9);
        assert!(dist_to_outline(pce, pce.lines[1].points[0]) < 1e-9);

        // RemovePoint rejoining the split curved edge keeps touching lines attached.
        let rem = authoring::apply(
            &ce.template,
            Command::RemovePoint {
                panel: idc.clone(),
                point: 1,
            },
        )
        .expect("RemovePoint rejoins curved edge keeping lines attached");
        let prem = rem.template.panels[0].polygon.as_ref().unwrap();
        assert!(dist_to_outline(prem, prem.lines[0].points[0]) < 1e-9);
        assert!(dist_to_outline(prem, prem.lines[1].points[0]) < 1e-9);
    }

    // 3. Audited commands: Unfold, MergeAlongSeam, Mirror, LinkedMirror, TrimLine, CutAndSew, SlashSpread.
    {
        // Unfold across straight left edge `e3` with curved bottom edge `e0` + touching line.
        let (mut t, id, e) = make_curved_panel(0.06);
        let el = authoring::edge_length(t.panels[0].polygon.as_ref().unwrap(), &e).unwrap();
        t = authoring::apply(
            &t,
            Command::PerpendicularLine {
                panel: id.clone(),
                path: e.clone(),
                at_m: el * 0.40,
                angle_degrees: 90.0,
                length_m: Some(0.06),
                reverse: false,
            },
        )
        .unwrap()
        .template;
        let straight_e3 = t.panels[0].polygon.as_ref().unwrap().edges[3].clone();
        let unf = authoring::apply(
            &t,
            Command::Unfold {
                panel: id.clone(),
                edge: straight_e3,
            },
        )
        .expect("Unfold with curved edge + touching line");
        let pu = unf.template.panels[0].polygon.as_ref().unwrap();
        assert_eq!(pu.lines.len(), 2);
        assert!(dist_to_outline(pu, pu.lines[0].points[0]) < 1e-9);
        assert!(dist_to_outline(pu, pu.lines[1].points[0]) < 1e-9);

        // Mirror (unlinked) and LinkedMirror on curved edge + touching line.
        let mir = authoring::apply(
            &t,
            Command::Mirror {
                panel: id.clone(),
                axis: MirrorAxis::X,
                copy_side: Some(1),
            },
        )
        .expect("Mirror with curved edge + touching line");
        assert!(
            dist_to_outline(
                mir.template.panels[1].polygon.as_ref().unwrap(),
                mir.template.panels[1].polygon.as_ref().unwrap().lines[0].points[0]
            ) < 1e-9
        );

        let lmir = authoring::apply(
            &t,
            Command::LinkedMirror {
                panel: id.clone(),
                axis: MirrorAxis::Y,
            },
        )
        .expect("LinkedMirror with curved edge + touching line");
        assert!(
            dist_to_outline(
                lmir.template.panels[1].polygon.as_ref().unwrap(),
                lmir.template.panels[1].polygon.as_ref().unwrap().lines[0].points[0]
            ) < 1e-9
        );

        // MergeAlongSeam where piece B has a curved edge with touching line (rotated 90 deg!).
        let mut tm = t.clone();
        let fabric = tm.fabrics[0].id.clone();
        tm = authoring::apply(
            &tm,
            Command::Polygon {
                points: vec![
                    DVec2::ZERO,
                    DVec2::new(0.30, 0.0),
                    DVec2::new(0.30, 0.30),
                    DVec2::new(0.0, 0.30),
                ],
                tangents: vec![],
                meshing: MeshingSettings::default(),
                fabric,
                replace: false,
            },
        )
        .unwrap()
        .template;
        let b_id = tm.panels[1].id.clone();
        let a_e1 = tm.panels[0].polygon.as_ref().unwrap().edges[1].clone();
        let b_e3 = tm.panels[1].polygon.as_ref().unwrap().edges[3].clone();
        tm.seams.push(SeamSpec {
            id: "merge_seam".into(),
            a: BoundaryRef {
                panel: id.clone(),
                edge: Some(a_e1),
                side: fashioncraft::garment::seam::Side::Top,
                range: [0.0, 1.0],
                reversed: false,
            },
            b: BoundaryRef {
                panel: b_id,
                edge: Some(b_e3),
                side: fashioncraft::garment::seam::Side::Top,
                range: [0.0, 1.0],
                reversed: false,
            },
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: fashioncraft::garment::seam::DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        let merged = authoring::apply(
            &tm,
            Command::MergeAlongSeam {
                seam: "merge_seam".into(),
            },
        )
        .expect("MergeAlongSeam with curved edge + touching line");
        let pm = merged.template.panels[0].polygon.as_ref().unwrap();
        assert!(dist_to_outline(pm, pm.lines[0].points[0]) < 1e-9);

        // TrimLine on a 3-point line touching a curved edge (outline is never re-flattened).
        let (mut tt, idt, et) = make_curved_panel(0.06);
        let p_on_curve = fashioncraft::garment::curves::arclength_point(
            &tt.panels[0]
                .polygon
                .as_ref()
                .unwrap()
                .edge_points(0)
                .unwrap(),
            0.4,
        );
        tt = authoring::apply(
            &tt,
            Command::InternalLine {
                panel: idt.clone(),
                points: vec![p_on_curve, DVec2::new(0.12, 0.14), DVec2::new(0.18, 0.20)],
                tangents: vec![DVec2::ZERO; 3],
            },
        )
        .unwrap()
        .template;
        let lid = tt.panels[0].polygon.as_ref().unwrap().lines[0].id.clone();
        let trimmed = authoring::apply(
            &tt,
            Command::TrimLine {
                panel: idt.clone(),
                line: lid,
                segment: 1,
            },
        )
        .expect("TrimLine keeps curved edge touch intact");
        assert_eq!(
            trimmed.template.panels[0].polygon.as_ref().unwrap().lines[0].points[0],
            p_on_curve
        );
        assert!(
            dist_to_outline(
                trimmed.template.panels[0].polygon.as_ref().unwrap(),
                p_on_curve
            ) < 1e-9
        );

        // CutAndSew across a piece with an OUTWARD-bulging curved edge (`depth = -0.06`) AND
        // an INWARD-concave curved edge (`depth = 0.06`) carrying touching zero-gap internal lines.
        for depth in [-0.06_f64, 0.06_f64] {
            let (mut tcs, idcs, ecs) = make_curved_panel(depth);
            let elcs =
                authoring::edge_length(tcs.panels[0].polygon.as_ref().unwrap(), &ecs).unwrap();
            tcs = authoring::apply(
                &tcs,
                Command::PerpendicularLine {
                    panel: idcs.clone(),
                    path: ecs.clone(),
                    at_m: elcs * 0.45,
                    angle_degrees: 90.0,
                    length_m: Some(0.05),
                    reverse: false,
                },
            )
            .unwrap()
            .template;
            // Straight horizontal cut across straight edges e1 (right) and e3 (left) at y = 0.22.
            tcs = authoring::apply(
                &tcs,
                Command::InternalLine {
                    panel: idcs.clone(),
                    points: vec![DVec2::new(0.0, 0.22), DVec2::new(0.30, 0.22)],
                    tangents: vec![DVec2::ZERO; 2],
                },
            )
            .unwrap()
            .template;
            let cut_id = tcs.panels[0].polygon.as_ref().unwrap().lines[1].id.clone();
            let cs = authoring::apply(
                &tcs,
                Command::CutAndSew {
                    panel: idcs.clone(),
                    line: cut_id.clone(),
                },
            )
            .unwrap_or_else(|err| panic!("CutAndSew depth={depth}: {err}"));
            let line_panel = cs
                .template
                .panels
                .iter()
                .find(|p| !p.polygon.as_ref().unwrap().lines.is_empty())
                .expect("panel carrying curved-edge line");
            let lp = line_panel.polygon.as_ref().unwrap();
            assert!(dist_to_outline(lp, lp.lines[0].points[0]) < 1e-9);

            // SlashSpread on the same curved piece rotates curved edge + touching line together.
            let ss = authoring::apply(
                &tcs,
                Command::SlashSpread {
                    panel: idcs,
                    line: cut_id,
                    degrees: 15.0,
                    side: SpreadSide::Both,
                },
            )
            .unwrap_or_else(|err| panic!("SlashSpread depth={depth}: {err}"));
            let pss = ss.template.panels[0].polygon.as_ref().unwrap();
            assert!(dist_to_outline(pss, pss.lines[0].points[0]) < 1e-9);
        }
        let _ = et;
    }

    // 4. Intentional handle/point drags (§3): never silently detach; re-attach or refuse naming the line.
    {
        let (mut t, id, e) = make_curved_panel(0.06);
        let el = authoring::edge_length(t.panels[0].polygon.as_ref().unwrap(), &e).unwrap();
        t = authoring::apply(
            &t,
            Command::PerpendicularLine {
                panel: id.clone(),
                path: e.clone(),
                at_m: el * 0.50,
                angle_degrees: 90.0,
                length_m: Some(0.08),
                reverse: false,
            },
        )
        .unwrap()
        .template;
        let line_id = t.panels[0].polygon.as_ref().unwrap().lines[0].id.clone();

        // 4a. Command::Shape handle drag outward (would silently detach without fix) & inward.
        for dy in [-0.04, 0.03] {
            let mut poly = t.panels[0].polygon.clone().unwrap();
            let c = poly.curves.get_mut(&e).unwrap();
            c[0].y += dy;
            c[1].y += dy;
            let dragged = authoring::apply(
                &t,
                Command::Shape {
                    panel: id.clone(),
                    polygon: poly,
                },
            )
            .unwrap_or_else(|err| panic!("Shape drag dy={dy}: {err}"));
            let pd = dragged.template.panels[0].polygon.as_ref().unwrap();
            assert!(
                dist_to_outline(pd, pd.lines[0].points[0]) < 1e-9,
                "Shape drag dy={dy} detached line"
            );
        }

        // 4b. Command::Shape handle drag that breaks the line must refuse naming the line.
        {
            let mut poly = t.panels[0].polygon.clone().unwrap();
            let c = poly.curves.get_mut(&e).unwrap();
            // Push curve far past the line's other endpoint (y ~ 0.125) up to y = 0.25.
            c[0].y += 0.24;
            c[1].y += 0.24;
            let err = authoring::apply(
                &t,
                Command::Shape {
                    panel: id.clone(),
                    polygon: poly,
                },
            )
            .err()
            .expect("over-pushed handle must fail");
            assert!(
                err.contains(&line_id),
                "refused handle drag must name line '{line_id}', got: {err}"
            );
        }

        // 4c. CurvePoint { curved: false } straightens curve and re-attaches touching line.
        let flat = authoring::apply(
            &t,
            Command::CurvePoint {
                panel: id.clone(),
                anchor: 0,
                curved: false,
            },
        )
        .expect("CurvePoint straightens curve keeping line attached");
        let pf = flat.template.panels[0].polygon.as_ref().unwrap();
        assert!(dist_to_outline(pf, pf.lines[0].points[0]) < 1e-9);

        // 4d. MovePoints, StyleLine bend, TargetLength all keep touching line attached.
        let moved = authoring::apply(
            &t,
            Command::MovePoints {
                panel: id.clone(),
                points: vec![1],
                delta: DVec2::new(0.03, 0.01),
            },
        )
        .expect("MovePoints keeps line attached");
        let pmv = moved.template.panels[0].polygon.as_ref().unwrap();
        assert!(dist_to_outline(pmv, pmv.lines[0].points[0]) < 1e-9);

        let bent = authoring::apply(
            &t,
            Command::StyleLine {
                moves: vec![],
                bends: vec![(id.clone(), e.clone(), DVec2::new(0.0, -0.02))],
                scales: vec![],
            },
        )
        .expect("StyleLine bend keeps line attached");
        let pbn = bent.template.panels[0].polygon.as_ref().unwrap();
        assert!(dist_to_outline(pbn, pbn.lines[0].points[0]) < 1e-9);

        let scaled = authoring::apply(
            &t,
            Command::TargetLength {
                panel: id.clone(),
                edge: e.clone(),
                target_m: el * 1.08,
            },
        )
        .expect("TargetLength keeps line attached");
        let psc = scaled.template.panels[0].polygon.as_ref().unwrap();
        assert!(dist_to_outline(psc, psc.lines[0].points[0]) < 1e-9);
    }
}

#[test]
fn low_6a_cut_and_extend_toward_existing_corner_extends_cleanly() {
    use fashioncraft::authoring::{self, Command, History};
    use fashioncraft::garment::domain::InternalLine;
    use fashioncraft::garment::meshing::MeshingSettings;
    use fashioncraft::garment::template::GarmentTemplate;

    let mut base = GarmentTemplate::two_panel_demo();
    base.version = 2;
    base.panels.clear();
    base.seams.clear();
    let fabric = base.fabrics[0].id.clone();
    base = authoring::apply(
        &base,
        Command::Polygon {
            points: vec![
                DVec2::ZERO,
                DVec2::new(0.3, 0.0),
                DVec2::new(0.3, 0.3),
                DVec2::new(0.0, 0.3),
            ],
            tangents: vec![],
            meshing: MeshingSettings::default(),
            fabric,
            replace: false,
        },
    )
    .unwrap()
    .template;
    let id = base.panels[0].id.clone();
    let e0 = base.panels[0].polygon.as_ref().unwrap().edges[0].clone();
    let el = authoring::edge_length(base.panels[0].polygon.as_ref().unwrap(), &e0).unwrap();

    // Line aimed straight at corner 0 (0, 0), and another aimed straight at corner 1 (0.3, 0),
    // plus a third aimed at the middle of e0 for negative-guard checks.
    {
        let p = base.panels[0].polygon.as_mut().unwrap();
        p.lines.push(InternalLine {
            id: "to_c0".into(),
            points: vec![DVec2::new(0.05, 0.05), DVec2::new(0.15, 0.15)],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        });
        p.lines.push(InternalLine {
            id: "to_c1".into(),
            points: vec![DVec2::new(0.25, 0.05), DVec2::new(0.15, 0.15)],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        });
        p.lines.push(InternalLine {
            id: "to_mid".into(),
            points: vec![DVec2::new(0.15, 0.05), DVec2::new(0.15, 0.15)],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        });
    }

    // Start-corner cases: exact 0.0 and sub-micron 5e-7 (previously "Insert position..." / "Zero-length polygon edge").
    for at_m in [0.0, 5e-7] {
        let mut hist = History::default();
        let res = authoring::apply(
            &base,
            Command::CutAndExtend {
                panel: id.clone(),
                line: "to_c0".into(),
                at_start: true,
                edge: e0.clone(),
                at_m,
            },
        )
        .unwrap_or_else(|e| panic!("CutAndExtend at start corner at_m={at_m} failed: {e}"));
        hist.record(base.clone());
        let poly = res.template.panels[0].polygon.as_ref().unwrap();
        assert_eq!(poly.edges.len(), 4, "must not split an existing corner");
        assert_eq!(res.new_point, Some(0));
        let l = poly.lines.iter().find(|l| l.id == "to_c0").unwrap();
        assert_eq!(l.points[0], poly.points[0]);
        let undone = hist.restore(&res.template, false).expect("undo");
        assert_eq!(
            serde_json::to_string(&undone.template).unwrap(),
            serde_json::to_string(&base).unwrap()
        );
    }

    // End-corner cases: exact edge length and edge_len - 5e-7.
    for at_m in [el, el - 5e-7] {
        let res = authoring::apply(
            &base,
            Command::CutAndExtend {
                panel: id.clone(),
                line: "to_c1".into(),
                at_start: true,
                edge: e0.clone(),
                at_m,
            },
        )
        .unwrap_or_else(|e| panic!("CutAndExtend at end corner at_m={at_m} failed: {e}"));
        let poly = res.template.panels[0].polygon.as_ref().unwrap();
        assert_eq!(poly.edges.len(), 4, "must not split an existing corner");
        assert_eq!(res.new_point, Some(1));
        let l = poly.lines.iter().find(|l| l.id == "to_c1").unwrap();
        assert_eq!(l.points[0], poly.points[1]);
    }

    // Bogus at_m=0.0 when the line aims at the middle of the edge is still refused clearly.
    let err_zero = authoring::apply(
        &base,
        Command::CutAndExtend {
            panel: id.clone(),
            line: "to_mid".into(),
            at_start: true,
            edge: e0.clone(),
            at_m: 0.0,
        },
    )
    .err()
    .expect("at_m=0.0 must fail when line aims at mid-edge");
    assert_eq!(err_zero, "Insert position must be a positive finite length");

    // Negative at_m is always refused.
    let err_neg = authoring::apply(
        &base,
        Command::CutAndExtend {
            panel: id,
            line: "to_c0".into(),
            at_start: true,
            edge: e0,
            at_m: -0.01,
        },
    )
    .err()
    .expect("negative at_m must fail");
    assert_eq!(err_neg, "Insert position must be a positive finite length");
}

#[test]
fn low_6b_offset_as_lines_bent_internal_line_extended_stays_inside_fabric() {
    use fashioncraft::authoring::{self, Command};
    use fashioncraft::garment::domain::InternalLine;
    use fashioncraft::garment::meshing::MeshingSettings;
    use fashioncraft::garment::polygon::PolygonPattern;
    use fashioncraft::garment::template::GarmentTemplate;

    let raw = r#"{"points": [[0.3628538534639764, 0.2516883133847315], [0.21491309181471221, 0.4528760114129374], [0.009495393045844014, 0.32733243301936], [0.0, 0.18911709902980037], [0.12221901170417761, 0.0], [0.2670807539420974, 0.08639311553033949]], "edges": ["edge_1", "edge_2", "edge_3", "edge_4", "edge_5", "edge_6"], "lines": [{"id": "s0", "points": [[0.08266452858663186, 0.311668976607816], [0.046091639376188306, 0.2815785071764469], [0.00476311406562111, 0.25844918441391557]], "tangents": [[0.0, 0.0], [0.0, 0.0], [0.0, 0.0]]}, {"id": "s1", "points": [[0.088576087675383, 0.05205779449931619], [0.1170387700495709, 0.10368838261392245], [0.1395302146613158, 0.13545130972454542]], "tangents": [[0.0, 0.0], [0.0, 0.0], [0.0, 0.0]]}]}"#;
    let mut val: serde_json::Value = serde_json::from_str(raw).unwrap();
    val.as_object_mut()
        .unwrap()
        .insert("subdivisions".into(), serde_json::json!(0));
    let poly: PolygonPattern = serde_json::from_value(val).unwrap();
    let mut t = GarmentTemplate::two_panel_demo();
    t.version = 2;
    t.panels.clear();
    t.seams.clear();
    let fabric = t.fabrics[0].id.clone();
    t = authoring::apply(
        &t,
        Command::Polygon {
            points: poly.points.clone(),
            tangents: vec![],
            meshing: MeshingSettings::default(),
            fabric,
            replace: false,
        },
    )
    .unwrap()
    .template;
    let pid = t.panels[0].id.clone();
    t.panels[0].polygon = Some(poly);

    for (reverse, extend) in [(false, true), (true, true), (false, false), (true, false)] {
        let res = authoring::apply(
            &t,
            Command::OffsetAsLines {
                panel: pid.clone(),
                path: Some("s1".into()),
                count: 2,
                distance_m: 0.010,
                reverse,
                extend,
            },
        )
        .unwrap_or_else(|e| {
            panic!("OffsetAsLines on s1 (reverse={reverse}, extend={extend}) failed: {e}")
        });
        let p = res.template.panels[0].polygon.as_ref().unwrap();
        assert_eq!(p.lines.len(), 4, "2 original + 2 offset copies");
        let x: Vec<glam::DVec3> = res
            .garment
            .mesh
            .uv
            .iter()
            .map(|u| glam::DVec3::new(u.x, u.y, 0.0))
            .collect();
        let tris: Vec<[usize; 3]> = res
            .garment
            .mesh
            .triangles
            .iter()
            .map(|t| t.vertices)
            .collect();
        OgcWorld::new(&x, tris, x.len(), std::iter::empty::<[usize; 2]>()).unwrap_or_else(|e| {
            panic!("OGC failed on OffsetAsLines reverse={reverse} extend={extend}: {e}")
        });
    }

    // Also test a shallow grazing approach against a straight boundary where even a 1/3-clamped
    // spline handle would bow across the outline; line_from_polyline_inside must fall back cleanly.
    let mut grazing = GarmentTemplate::two_panel_demo();
    grazing.version = 2;
    grazing.panels.clear();
    grazing.seams.clear();
    let fabric = grazing.fabrics[0].id.clone();
    grazing = authoring::apply(
        &grazing,
        Command::Polygon {
            points: vec![
                DVec2::ZERO,
                DVec2::new(0.4, 0.0),
                DVec2::new(0.4, 0.3),
                DVec2::new(0.0, 0.3),
            ],
            tangents: vec![],
            meshing: MeshingSettings::default(),
            fabric,
            replace: false,
        },
    )
    .unwrap()
    .template;
    let gid = grazing.panels[0].id.clone();
    grazing.panels[0]
        .polygon
        .as_mut()
        .unwrap()
        .lines
        .push(InternalLine {
            id: "graze".into(),
            points: vec![
                DVec2::new(0.02, 0.0105),
                DVec2::new(0.07, 0.013),
                DVec2::new(0.28, 0.055),
            ],
            tangents: vec![DVec2::ZERO; 3],
            closed: false,
            group: None,
        });
    let res = authoring::apply(
        &grazing,
        Command::OffsetAsLines {
            panel: gid,
            path: Some("graze".into()),
            count: 1,
            distance_m: 0.008,
            reverse: true,
            extend: true,
        },
    )
    .expect("grazing bent offset line with extend=true must stay inside fabric");
    assert_eq!(
        res.template.panels[0].polygon.as_ref().unwrap().lines.len(),
        2
    );
}

#[test]
fn fix4_scale_panel_fit_pieces_remove_point_and_random_outline_edits() {
    use fashioncraft::authoring::{self, Command, History};
    use fashioncraft::garment::{
        domain::InternalLine,
        grading::{Grading, PanelRules, Rule as GradeRule, apply::grade_polygon},
        meshing::MeshingSettings,
        polygon::PolygonPattern,
        shapes::MirrorAxis,
        template::GarmentTemplate,
    };
    use std::collections::BTreeMap;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    struct Rng(u64);
    impl Rng {
        fn f(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
        fn n(&mut self, k: usize) -> usize {
            ((self.f() * k as f64) as usize).min(k - 1)
        }
    }

    fn gap(p: &PolygonPattern, q: DVec2) -> f64 {
        let o = p.outer_points().unwrap();
        (0..o.len())
            .map(|i| {
                let (a, b) = (o[i], o[(i + 1) % o.len()]);
                let s = ((q - a).dot(b - a) / (b - a).length_squared()).clamp(0., 1.);
                q.distance(a + (b - a) * s)
            })
            .fold(f64::MAX, f64::min)
    }

    fn ends(t: &GarmentTemplate) -> Vec<(String, String, bool, f64)> {
        t.panels
            .iter()
            .filter_map(|p| p.polygon.as_ref().map(|q| (p.id.clone(), q)))
            .flat_map(|(id, q)| {
                q.lines
                    .iter()
                    .flat_map(|l| {
                        [
                            (id.clone(), l.id.clone(), true, gap(q, l.points[0])),
                            (
                                id.clone(),
                                l.id.clone(),
                                false,
                                gap(q, *l.points.last().unwrap()),
                            ),
                        ]
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn build_random_panel(r: &mut Rng) -> Option<(GarmentTemplate, String)> {
        let mut t = GarmentTemplate::two_panel_demo();
        t.version = 2;
        t.panels.clear();
        t.seams.clear();
        let fabric = t.fabrics[0].id.clone();
        let k = 4 + r.n(3);
        let s = 0.15 + 0.15 * r.f();
        let pts = (0..k)
            .map(|i| {
                #[allow(clippy::approx_constant)]
                let a = 6.283185307 * (i as f64 + 0.3 * r.f()) / k as f64;
                DVec2::new(a.cos(), a.sin()) * s * (0.75 + 0.25 * r.f())
            })
            .collect();
        let Ok(e) = authoring::apply(
            &t,
            Command::Polygon {
                points: pts,
                tangents: vec![],
                meshing: MeshingSettings::default(),
                fabric,
                replace: false,
            },
        ) else {
            return None;
        };
        t = e.template;
        let id = t.panels[0].id.clone();
        {
            let p = t.panels[0].polygon.as_mut().unwrap();
            let m = p.points.len();
            for i in 0..m {
                if r.f() < 0.6 {
                    let (a, b) = (p.points[i], p.points[(i + 1) % m]);
                    let w = (b - a).perp() * (0.2 * (r.f() - 0.5));
                    p.curves.insert(
                        p.edges[i].clone(),
                        [a.lerp(b, 0.3) + w, a.lerp(b, 0.7) + w * r.f()],
                    );
                }
            }
        }
        if t.compile().is_err() {
            return None;
        }
        for _ in 0..1 + r.n(3) {
            let p = t.panels[0].polygon.as_ref().unwrap();
            let e = p.edges[r.n(p.edges.len())].clone();
            let l = authoring::edge_length(p, &e).unwrap();
            if let Ok(x) = authoring::apply(
                &t,
                Command::PerpendicularLine {
                    panel: id.clone(),
                    path: e,
                    at_m: l * (0.1 + 0.8 * r.f()),
                    angle_degrees: 60. + 60. * r.f(),
                    length_m: if r.f() < 0.4 {
                        None
                    } else {
                        Some(0.02 + 0.05 * r.f())
                    },
                    reverse: false,
                },
            ) {
                t = x.template;
            }
        }
        Some((t, id))
    }

    // 1. Seeded Mac random outline-edit program (400 seeds x 3 steps = up to 1,200 edits).
    let mut scale_ok = 0usize;
    let mut remove_named_refusals = 0usize;
    for seed in 0..400u64 {
        let mut r = Rng(0xA24BAED4963EE407 ^ (seed + 1).wrapping_mul(0x9FB21C651E98DF25));
        for _ in 0..8 {
            r.f();
        }
        let Some((mut t, id)) = build_random_panel(&mut r) else {
            continue;
        };
        for step in 0..3 {
            let Some(pan) = t.panels.iter().find(|p| p.id == id) else {
                break;
            };
            let p = pan.polygon.clone().unwrap();
            if p.lines.is_empty() {
                break;
            }
            let i = r.n(p.points.len());
            let e = p.edges[i].clone();
            let l = authoring::edge_length(&p, &e).unwrap();
            let d = DVec2::new(r.f() - 0.5, r.f() - 0.5) * [0.002, 0.02][r.n(2)];
            let (name, cmd) = match r.n(11) {
                0 => (
                    "Split",
                    Command::SplitBoundary {
                        panel: id.clone(),
                        edge: e,
                        at_m: l * (0.1 + 0.8 * r.f()),
                    },
                ),
                1 => (
                    "MovePoints",
                    Command::MovePoints {
                        panel: id.clone(),
                        points: vec![i],
                        delta: d,
                    },
                ),
                2 => (
                    "Anchor",
                    Command::Anchor {
                        panel: id.clone(),
                        anchor: i,
                        position: p.points[i] + d,
                    },
                ),
                3 | 4 => {
                    let mut q = p.clone();
                    let Some(h) = q.curves.get_mut(&e) else {
                        continue;
                    };
                    h[r.n(2)] += d;
                    (
                        "Shape (handle nudged)",
                        Command::Shape {
                            panel: id.clone(),
                            polygon: q,
                        },
                    )
                }
                5 => (
                    "RemovePoint",
                    Command::RemovePoint {
                        panel: id.clone(),
                        point: i,
                    },
                ),
                6 => (
                    "CurvePoint",
                    Command::CurvePoint {
                        panel: id.clone(),
                        anchor: i,
                        curved: r.f() < 0.5,
                    },
                ),
                7 => (
                    "ScalePanel",
                    Command::ScalePanel {
                        panel: id.clone(),
                        scale: DVec2::new(0.8 + 0.4 * r.f(), 0.8 + 0.4 * r.f()),
                    },
                ),
                8 => (
                    "Mirror",
                    Command::Mirror {
                        panel: id.clone(),
                        axis: if r.f() < 0.5 {
                            MirrorAxis::X
                        } else {
                            MirrorAxis::Y
                        },
                        copy_side: if r.f() < 0.5 { None } else { Some(1) },
                    },
                ),
                9 => (
                    "OptimizeCurvePoints",
                    Command::OptimizeCurvePoints {
                        panels: vec![id.clone()],
                        ratio: r.f(),
                    },
                ),
                _ => (
                    "CleanUpPoints",
                    Command::CleanUpPoints {
                        panels: vec![id.clone()],
                        overlap_m: 0.001,
                        straight_degrees: Some(1.),
                    },
                ),
            };
            let b = ends(&t);
            let res = catch_unwind(AssertUnwindSafe(|| authoring::apply(&t, cmd)))
                .unwrap_or_else(|_| panic!("seed={seed} step={step} {name}: PANIC"));
            match res {
                Err(err) => {
                    if err.contains("internal line") || err.contains("Junction angle") {
                        assert!(
                            p.lines.iter().any(|ln| err.contains(&ln.id)),
                            "seed={seed} step={step} {name} refused without naming a line: {err}"
                        );
                        if name == "RemovePoint" {
                            remove_named_refusals += 1;
                        }
                    }
                    assert_ne!(
                        name, "ScalePanel",
                        "seed={seed} step={step}: ScalePanel refused unexpectedly: {err}"
                    );
                }
                Ok(ed) => {
                    if name == "ScalePanel" {
                        scale_ok += 1;
                    }
                    let a = ends(&ed.template);
                    for (pi, li, st, g) in &b {
                        if *g > 1e-9 {
                            continue;
                        }
                        let after = a
                            .iter()
                            .find(|x| (&x.0, &x.1, &x.2) == (pi, li, st))
                            .unwrap_or_else(|| {
                                panic!("seed={seed} step={step} {name}: line {li} disappeared")
                            });
                        assert!(
                            after.3 <= 1e-9,
                            "seed={seed} step={step} {name} {li} start={st}: end came loose (gap={:.3e})",
                            after.3
                        );
                    }
                    let re: GarmentTemplate =
                        serde_json::from_str(&serde_json::to_string(&ed.template).unwrap())
                            .unwrap();
                    let g_re = re.compile().unwrap_or_else(|e| {
                        panic!("seed={seed} step={step} {name}: reload compile failed: {e}")
                    });
                    assert_eq!(
                        g_re.mesh.uv, ed.garment.mesh.uv,
                        "seed={seed} step={step} {name}: reload mesh differs"
                    );
                    t = ed.template;
                }
            }
        }
    }
    assert!(
        scale_ok >= 80,
        "expected >= 80 ScalePanel runs, got {scale_ok}"
    );
    assert!(
        remove_named_refusals >= 5,
        "expected >= 5 named RemovePoint line refusals, got {remove_named_refusals}"
    );

    // 2. Seeded extra sweep (120 seeds): FitPieces, StyleLine (bends & scales), and Grading.
    for seed in 0..120u64 {
        let mut r = Rng(0x517CC1B727220A95 ^ (seed + 1).wrapping_mul(0x9E3779B97F4A7C15));
        for _ in 0..8 {
            r.f();
        }
        let Some((t, id)) = build_random_panel(&mut r) else {
            continue;
        };
        let p = t.panels[0].polygon.clone().unwrap();
        if p.lines.is_empty() {
            continue;
        }
        let i = r.n(p.points.len());
        let e = p.edges[i].clone();
        let d = DVec2::new(r.f() - 0.5, r.f() - 0.5) * [0.002, 0.02][r.n(2)];
        let sc = DVec2::new(0.8 + 0.4 * r.f(), 0.8 + 0.4 * r.f());
        let b = ends(&t);
        for (name, cmd) in [
            (
                "FitPieces",
                Command::FitPieces {
                    scales: vec![(id.clone(), sc)],
                },
            ),
            (
                "StyleLine(bend)",
                Command::StyleLine {
                    moves: vec![],
                    bends: vec![(id.clone(), e.clone(), d)],
                    scales: vec![],
                },
            ),
            (
                "StyleLine(scale)",
                Command::StyleLine {
                    moves: vec![],
                    bends: vec![],
                    scales: vec![(id.clone(), e, 0.85 + 0.3 * r.f())],
                },
            ),
        ] {
            let res = catch_unwind(AssertUnwindSafe(|| authoring::apply(&t, cmd)))
                .unwrap_or_else(|_| panic!("extra seed={seed} {name}: PANIC"));
            match res {
                Err(err) => {
                    assert_ne!(
                        name, "FitPieces",
                        "extra seed={seed}: FitPieces refused unexpectedly: {err}"
                    );
                    if err.contains("internal line") || err.contains("Junction angle") {
                        assert!(
                            p.lines.iter().any(|ln| err.contains(&ln.id)),
                            "extra seed={seed} {name} refused without naming a line: {err}"
                        );
                    }
                }
                Ok(ed) => {
                    let a = ends(&ed.template);
                    for (pi, li, st, g) in &b {
                        if *g > 1e-9 {
                            continue;
                        }
                        let after = a
                            .iter()
                            .find(|x| (&x.0, &x.1, &x.2) == (pi, li, st))
                            .unwrap();
                        assert!(
                            after.3 <= 1e-9,
                            "extra seed={seed} {name} {li} start={st}: end came loose (gap={:.3e})",
                            after.3
                        );
                    }
                    let re: GarmentTemplate =
                        serde_json::from_str(&serde_json::to_string(&ed.template).unwrap())
                            .unwrap();
                    assert_eq!(re.compile().unwrap().mesh.uv, ed.garment.mesh.uv);
                }
            }
        }

        // Graded sizes S & L with point and curve rules.
        let mut gr = Grading::new("body", &["S", "M", "L"], 1).unwrap();
        let gid = gr.groups[0].id.clone();
        gr.assign(std::slice::from_ref(&id), &gid).unwrap();
        let mut rules = PanelRules::default();
        for edge in &p.edges {
            if r.f() < 0.5 {
                rules.points.insert(
                    edge.clone(),
                    GradeRule {
                        deltas: BTreeMap::new(),
                        step: Some(DVec2::new((r.f() - 0.5) * 0.02, (r.f() - 0.5) * 0.02)),
                    },
                );
            }
            if p.curves.contains_key(edge) && r.f() < 0.5 {
                rules.curves.insert(
                    edge.clone(),
                    GradeRule {
                        deltas: BTreeMap::new(),
                        step: Some(DVec2::new((r.f() - 0.5) * 0.01, (r.f() - 0.5) * 0.01)),
                    },
                );
            }
        }
        for sz in &gr.groups[0].sizes {
            if gr.groups[0].is_base(&sz.id) {
                continue;
            }
            let gp = grade_polygon(&p, Some(&rules), &gr.groups[0], &sz.id).unwrap();
            if let Some(prob) = gp.problem {
                if prob.contains("internal line") || prob.contains("Junction angle") {
                    assert!(
                        p.lines.iter().any(|ln| prob.contains(&ln.id)),
                        "extra seed={seed} grade {} problem unnamed: {prob}",
                        sz.name
                    );
                }
            } else {
                for (pi, li, st, g) in &b {
                    if *g > 1e-9 || pi != &id {
                        continue;
                    }
                    let l = gp.polygon.lines.iter().find(|l| &l.id == li).unwrap();
                    let q = if *st {
                        l.points[0]
                    } else {
                        *l.points.last().unwrap()
                    };
                    assert!(
                        gap(&gp.polygon, q) <= 1e-9,
                        "extra seed={seed} grade {} {li}: end came loose",
                        sz.name
                    );
                }
            }
        }
    }

    // 3. Explicit invariants: ScalePanel & FitPieces single undo, untouched interior lines
    // bit-identical, straight-only panels unchanged, and RemovePoint convex & reflex refusals name lines.
    let mut base = GarmentTemplate::two_panel_demo();
    base.version = 2;
    base.panels.clear();
    base.seams.clear();
    let fabric = base.fabrics[0].id.clone();
    base = authoring::apply(
        &base,
        Command::Polygon {
            points: vec![
                DVec2::ZERO,
                DVec2::new(0.3, 0.0),
                DVec2::new(0.3, 0.3),
                DVec2::new(0.0, 0.3),
            ],
            tangents: vec![],
            meshing: MeshingSettings::default(),
            fabric: fabric.clone(),
            replace: false,
        },
    )
    .unwrap()
    .template;
    let id = base.panels[0].id.clone();
    let e0 = base.panels[0].polygon.as_ref().unwrap().edges[0].clone();
    {
        let p = base.panels[0].polygon.as_mut().unwrap();
        p.curves.insert(
            e0.clone(),
            [DVec2::new(0.075, 0.06), DVec2::new(0.225, 0.06)],
        );
        p.lines.push(InternalLine {
            id: "interior_untouched".into(),
            points: vec![DVec2::new(0.10, 0.18), DVec2::new(0.20, 0.22)],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        });
    }
    let el = authoring::edge_length(base.panels[0].polygon.as_ref().unwrap(), &e0).unwrap();
    let base = authoring::apply(
        &base,
        Command::PerpendicularLine {
            panel: id.clone(),
            path: e0,
            at_m: el * 0.4,
            angle_degrees: 90.0,
            length_m: Some(0.06),
            reverse: false,
        },
    )
    .unwrap()
    .template;
    let j_before = base.compile().unwrap().junction_vertices.len();
    for scale in [DVec2::new(1.15, 1.15), DVec2::new(1.18, 0.84)] {
        let mut hist = History::default();
        let sc_edit = authoring::apply(
            &base,
            Command::ScalePanel {
                panel: id.clone(),
                scale,
            },
        )
        .expect("ScalePanel on curved panel with touching line must succeed");
        hist.record(base.clone());
        let p_after = sc_edit.template.panels[0].polygon.as_ref().unwrap();
        let touching = p_after
            .lines
            .iter()
            .find(|l| l.id != "interior_untouched")
            .unwrap();
        assert!(gap(p_after, touching.points[0]) <= 1e-9);
        assert!(sc_edit.garment.junction_vertices.len() >= j_before);
        // Untouched interior line scales purely affinely (bit-identical to direct affine map + normalize).
        let orig_int = base.panels[0]
            .polygon
            .as_ref()
            .unwrap()
            .lines
            .iter()
            .find(|l| l.id == "interior_untouched")
            .unwrap();
        let after_int = p_after
            .lines
            .iter()
            .find(|l| l.id == "interior_untouched")
            .unwrap();
        let expected_span = (orig_int.points[1] - orig_int.points[0]) * scale;
        let actual_span = after_int.points[1] - after_int.points[0];
        assert!(actual_span.distance(expected_span) <= 1e-15);
        let undone = hist.restore(&sc_edit.template, false).expect("undo");
        assert_eq!(
            serde_json::to_string(&undone.template).unwrap(),
            serde_json::to_string(&base).unwrap()
        );

        let fit_edit = authoring::apply(
            &base,
            Command::FitPieces {
                scales: vec![(id.clone(), scale)],
            },
        )
        .expect("FitPieces on curved panel with touching line must succeed");
        let p_fit = fit_edit.template.panels[0].polygon.as_ref().unwrap();
        let touching_fit = p_fit
            .lines
            .iter()
            .find(|l| l.id != "interior_untouched")
            .unwrap();
        assert!(gap(p_fit, touching_fit.points[0]) <= 1e-9);
        assert!(fit_edit.garment.junction_vertices.len() >= j_before);
    }

    // RemovePoint on a concave (reflex) corner must refuse naming the line rather than detaching.
    let mut reflex = GarmentTemplate::two_panel_demo();
    reflex.version = 2;
    reflex.panels.clear();
    reflex.seams.clear();
    reflex = authoring::apply(
        &reflex,
        Command::Polygon {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(0.15, 0.06), // reflex corner (index 1)
                DVec2::new(0.30, 0.0),
                DVec2::new(0.30, 0.30),
                DVec2::new(0.0, 0.30),
            ],
            tangents: vec![],
            meshing: MeshingSettings::default(),
            fabric,
            replace: false,
        },
    )
    .unwrap()
    .template;
    let rid = reflex.panels[0].id.clone();
    let re0 = reflex.panels[0].polygon.as_ref().unwrap().edges[0].clone();
    let rel = authoring::edge_length(reflex.panels[0].polygon.as_ref().unwrap(), &re0).unwrap();
    let reflex = authoring::apply(
        &reflex,
        Command::PerpendicularLine {
            panel: rid.clone(),
            path: re0,
            at_m: rel * 0.5,
            angle_degrees: 90.0,
            length_m: Some(0.06),
            reverse: false,
        },
    )
    .unwrap()
    .template;
    let r_line_id = reflex.panels[0].polygon.as_ref().unwrap().lines[0]
        .id
        .clone();
    let reflex_err = authoring::apply(
        &reflex,
        Command::RemovePoint {
            panel: rid,
            point: 1,
        },
    )
    .err()
    .expect("RemovePoint on reflex corner with touching line must refuse instead of detaching");
    assert!(
        reflex_err.contains(&r_line_id),
        "reflex RemovePoint refusal must name '{r_line_id}': {reflex_err}"
    );
}

#[test]
fn lows2_seed_26795_and_seed_23309() {
    use fashioncraft::authoring::{self, Command};
    use fashioncraft::garment::{
        meshing::MeshingSettings, polygon::PolygonPattern, template::GarmentTemplate,
    };
    use serde_json::Value;

    let load_panel = |json: &str| -> (GarmentTemplate, String) {
        let mut v: Value = serde_json::from_str(json).unwrap();
        let panel_id = v
            .as_object_mut()
            .unwrap()
            .remove("panel")
            .unwrap()
            .as_str()
            .unwrap()
            .to_string();
        v.as_object_mut()
            .unwrap()
            .insert("subdivisions".into(), serde_json::json!(0));
        let poly: PolygonPattern = serde_json::from_value(v).unwrap();
        let mut t = GarmentTemplate::two_panel_demo();
        t.version = 2;
        t.panels.clear();
        t.seams.clear();
        let fabric = t.fabrics[0].id.clone();
        t = authoring::apply(
            &t,
            Command::Polygon {
                points: poly.points.clone(),
                tangents: vec![],
                meshing: MeshingSettings::default(),
                fabric,
                replace: false,
            },
        )
        .unwrap()
        .template;
        t.panels[0].id = panel_id.clone();
        t.panels[0].polygon = Some(poly);
        (t, panel_id)
    };

    // 1. Seed 26795: CutAndExtend on s1 splits curved edge_1; re-flattening leaves s2's unattached
    //    interior point s2[1] 4.67 um outside edge_1_2 while s2[0] and s2[2] sit at dist == 0.0
    //    (with 1-ULP perp > 0.0) on slanted edge_1_2. Arrangement must converge via the stall-
    //    recovery zero-distance contour split and refuse clearly naming 's2' (not non-convergence).
    let j1 = r#"{"panel": "panel_1", "points": [[0.3130447851550735, 0.21877770629692037], [0.18320593291972903, 0.2976089609930118], [0.0, 0.2806175249287305], [0.02648394257400352, 0.011441146321237994], [0.08349380926237873, 0.009009003855789842], [0.29466651649891784, 0.0]], "edges": ["edge_1", "edge_2", "edge_3", "edge_4", "edge_4_2", "edge_5"], "curves": {"edge_1": [[0.2707223081711585, 0.24565564044687366], [0.2265770984111414, 0.27245826704354476]]}, "holes": [], "lines": [{"id": "s0", "points": [[0.20083441185732043, 0.13758966754189966], [0.08149130759720428, 0.27980325432315933]], "tangents": [[0.0, 0.0], [0.0, 0.0]]}, {"id": "s1", "points": [[0.08349380926237873, 0.009009003855789842], [0.17617873739596596, 0.19160377365522768], [0.23654586694508417, 0.2652237861995393]], "tangents": [[0.0, 0.0], [0.0, 0.0], [0.0, 0.0]]}, {"id": "s2", "points": [[0.23104375467887317, 0.2693323500172867], [0.23111708450405896, 0.2692901507481646], [0.23118880320846483, 0.2692452679116392]], "tangents": [[0.0, 0.0], [0.0, 0.0], [0.0, 0.0]]}, {"id": "offset_1", "points": [[0.007003208980541422, 0.2812670376150354], [0.03358084516758065, 0.011138379814778093]], "tangents": [[0.0, 0.0], [0.0, 0.0]]}]}"#;
    let (t1, id1) = load_panel(j1);
    t1.compile().expect("Seed 26795 compiles before edit");
    let err1 = authoring::apply(
        &t1,
        Command::CutAndExtend {
            panel: id1.clone(),
            line: "s1".into(),
            at_start: false,
            edge: "edge_1".into(),
            at_m: 0.08940155070353281,
        },
    )
    .err()
    .expect("Seed 26795 CutAndExtend must refuse because s2[1] lies outside re-flattened edge_1_2");
    assert!(
        err1.contains("The internal line must stay inside the fabric") && err1.contains("'s2'"),
        "expected clear refusal naming 's2', got: {err1}"
    );
    let err1_split = authoring::apply(
        &t1,
        Command::SplitBoundary {
            panel: id1.clone(),
            edge: "edge_1".into(),
            at_m: 0.08940155070353281,
        },
    )
    .err()
    .expect("Seed 26795 SplitBoundary alone must refuse naming 's2'");
    assert!(
        err1_split.contains("The internal line must stay inside the fabric")
            && err1_split.contains("'s2'"),
        "expected clear SplitBoundary refusal naming 's2', got: {err1_split}"
    );
    // Without s2, the exact same CutAndExtend succeeds cleanly and passes OGC.
    let mut t1_nos2 = t1.clone();
    t1_nos2.panels[0]
        .polygon
        .as_mut()
        .unwrap()
        .lines
        .retain(|l| l.id != "s2");
    let ed1_ok = authoring::apply(
        &t1_nos2,
        Command::CutAndExtend {
            panel: id1,
            line: "s1".into(),
            at_start: false,
            edge: "edge_1".into(),
            at_m: 0.08940155070353281,
        },
    )
    .expect("Seed 26795 CutAndExtend without s2 must succeed");
    let x1: Vec<glam::DVec3> = ed1_ok
        .garment
        .mesh
        .uv
        .iter()
        .map(|u| glam::DVec3::new(u.x, u.y, 0.0))
        .collect();
    let tris1: Vec<[usize; 3]> = ed1_ok
        .garment
        .mesh
        .triangles
        .iter()
        .map(|t| t.vertices)
        .collect();
    OgcWorld::new(&x1, tris1, x1.len(), std::iter::empty::<[usize; 2]>())
        .expect("Seed 26795 without s2 passes OgcWorld::new");

    // 2. Seed 23309: ExtendLine on s2 lands exact zero-gap on s1 (23.85 deg); Step 2 snaps s1[1]
    //    0.624 um onto hole rim h1..h2, shifting s1 by 0.23 um across s2[1]. Phase 3C Step 2c
    //    re-attaches originally exact-touching free end s2[1] onto the moved s1 instead of leaving
    //    a 0.575 um dangling stub, so ExtendLine succeeds, passes OGC, and is invariant to reload
    //    and line order/reversal.
    let j2 = r#"{"panel": "panel_1", "points": [[0.35577556046094605, 0.19869300704562726], [0.2186556413409177, 0.29464575880136556], [0.0417568512767519, 0.29430588859468193], [0.0, 0.10188378442003407], [0.09380367796757587, 0.0], [0.26344945215202115, 0.07739492024422724]], "edges": ["edge_1", "edge_2", "edge_3", "edge_4", "edge_5", "edge_6"], "curves": {}, "holes": [{"points": [[0.15024019719970208, 0.14915389318432268], [0.15024019719970208, 0.1731538931843227], [0.1742401971997021, 0.1731538931843227], [0.1742401971997021, 0.14915389318432268]], "edges": ["h0", "h1", "h2", "h3"]}], "lines": [{"id": "s0", "points": [[0.09380367796757587, 0.0], [0.32415701769413885, 0.22081879449103795]], "tangents": [[0.0, 0.0], [0.0, 0.0]]}, {"id": "s1", "points": [[0.35577556046094605, 0.19869300704562726], [0.16557890989268625, 0.17315451713939198]], "tangents": [[0.0, 0.0], [0.0, 0.0]]}, {"id": "s2", "points": [[0.05119398416656823, 0.04628002815546437], [0.2553561885337908, 0.17136813593805897]], "tangents": [[0.0, 0.0], [0.0, 0.0]]}, {"id": "offset_1", "points": [[0.224944097331702, 0.059828205838160245], [0.33937603607182854, 0.2101689436033475]], "tangents": [[0.0, 0.0], [0.0, 0.0]]}, {"id": "offset_2", "points": [[0.1864387425113831, 0.0422614914320936], [0.32297651168271097, 0.22164488016106773]], "tangents": [[0.0, 0.0], [0.0, 0.0]]}]}"#;
    let (t2, id2) = load_panel(j2);
    t2.compile().expect("Seed 23309 compiles before edit");
    let ed2 = authoring::apply(
        &t2,
        Command::ExtendLine {
            panel: id2,
            line: "s2".into(),
            at_start: false,
        },
    )
    .expect("Seed 23309 ExtendLine on s2 must succeed");
    assert!(!ed2.garment.junction_vertices.is_empty());
    let x2: Vec<glam::DVec3> = ed2
        .garment
        .mesh
        .uv
        .iter()
        .map(|u| glam::DVec3::new(u.x, u.y, 0.0))
        .collect();
    let tris2: Vec<[usize; 3]> = ed2
        .garment
        .mesh
        .triangles
        .iter()
        .map(|t| t.vertices)
        .collect();
    OgcWorld::new(&x2, tris2, x2.len(), std::iter::empty::<[usize; 2]>())
        .expect("Seed 23309 extended mesh passes OgcWorld::new");
    let re2: GarmentTemplate =
        serde_json::from_str(&serde_json::to_string(&ed2.template).unwrap()).unwrap();
    assert_eq!(re2.compile().unwrap().mesh.uv, ed2.garment.mesh.uv);
    // Line-order and reversal invariance on the extended panel.
    let mut rev_t = ed2.template.clone();
    {
        let lines = &mut rev_t.panels[0].polygon.as_mut().unwrap().lines;
        lines.reverse();
        for l in lines.iter_mut() {
            l.points.reverse();
            l.tangents.reverse();
        }
    }
    let rev_g = rev_t
        .compile()
        .expect("Seed 23309 compiles under line order/direction reversal");
    assert_eq!(
        rev_g.mesh.uv, ed2.garment.mesh.uv,
        "Seed 23309 must stay bit-identical under line order and direction reversal"
    );
}

#[path = "support/crossing_lines_step3.rs"]
mod step3;

#[path = "support/crossing_lines_step4.rs"]
mod step4;

#[path = "support/crossing_lines_fix5.rs"]
mod fix5;

#[path = "support/crossing_lines_final.rs"]
mod final_round;

#[path = "support/crossing_lines_final2.rs"]
mod final2;
