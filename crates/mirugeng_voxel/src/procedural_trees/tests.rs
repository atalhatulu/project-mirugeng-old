    use super::*;

    #[test]
    fn test_tree_kind_constants_and_indices() {
        assert_eq!(TREE_KIND_COUNT, 10);
        assert_eq!(TREE_LOD_COUNT, 3);
        assert_eq!(TREE_ATLAS_SLOTS, 30);

        let expected = [
            (ProcTreeKind::Oak, 0),
            (ProcTreeKind::Birch, 1),
            (ProcTreeKind::AutumnOak, 2),
            (ProcTreeKind::WeepingWillow, 3),
            (ProcTreeKind::Pine, 4),
            (ProcTreeKind::Jungle, 5),
            (ProcTreeKind::Acacia, 6),
            (ProcTreeKind::Palm, 7),
            (ProcTreeKind::Cherry, 8),
            (ProcTreeKind::Redwood, 9),
        ];
        for &(kind, idx) in &expected {
            assert_eq!(ALL_TREE_KINDS[idx], kind);
            assert_eq!(tree_kind_index(kind), idx);
        }
    }

    #[test]
    fn test_all_ten_tree_species_skeletons_and_canonical_voxels() {
        for (ki, &kind) in ALL_TREE_KINDS.iter().enumerate() {
            let skel = build_tree_skeleton(kind, 987_654 + ki as u64, TREE_LOD_VOXEL_M[0]);
            assert!(!skel.trunk_segs.is_empty(), "{kind:?} trunk_segs empty");
            assert!(!skel.leaf_shelves.is_empty(), "{kind:?} leaf_shelves empty");
            assert!(skel.max_radius > 1.0, "{kind:?} max_radius too small");
            assert!(skel.total_height > 5.0, "{kind:?} total_height too small");

            let vox = get_canonical_tree_voxels(ki);
            assert!(!vox.solid.is_empty(), "{kind:?} canonical solid empty");
            let has_trunk = vox.solid.iter().any(|&(_, _, _, m)| m == skel.trunk_mat);
            let has_leaves = vox.solid.iter().any(|&(_, _, _, m)| m == skel.leaf_mat);
            assert!(has_trunk, "{kind:?} missing trunk_mat {}", skel.trunk_mat);
            assert!(has_leaves, "{kind:?} missing leaf_mat {}", skel.leaf_mat);
        }

        let palm = build_tree_skeleton(ProcTreeKind::Palm, 111, TREE_LOD_VOXEL_M[0]);
        assert_eq!(palm.trunk_mat, material::WOOD);
        assert_eq!(palm.leaf_mat, material::LEAVES);
        assert!(palm.total_height >= 8.5);

        let cherry = build_tree_skeleton(ProcTreeKind::Cherry, 222, TREE_LOD_VOXEL_M[0]);
        assert_eq!(cherry.trunk_mat, material::WOOD);
        assert_eq!(cherry.leaf_mat, material::CHERRY_LEAVES);
        assert!(cherry.total_height >= 6.5);

        let redwood = build_tree_skeleton(ProcTreeKind::Redwood, 333, TREE_LOD_VOXEL_M[0]);
        assert_eq!(redwood.trunk_mat, material::WOOD);
        assert_eq!(redwood.leaf_mat, material::LEAVES);
        assert!(redwood.total_height >= 14.0);
        let oak = build_tree_skeleton(ProcTreeKind::Oak, 333, TREE_LOD_VOXEL_M[0]);
        assert!(redwood.total_height > oak.total_height);
    }

    #[test]
    fn test_bake_procedural_tree_lod_meshes_all_30_slots() {
        let atlas = bake_procedural_tree_lod_meshes();
        assert!(!atlas.vertices.is_empty());
        assert!(!atlas.indices.is_empty());

        for slot in 0..TREE_ATLAS_SLOTS {
            let r = atlas.ranges[slot];
            assert!(r.index_count > 0, "atlas slot {slot} has 0 indices");
            assert!(
                (r.index_offset as usize) + (r.index_count as usize) <= atlas.indices.len(),
                "atlas slot {slot} index range out of bounds"
            );
            assert!(
                r.vertex_offset >= 0 && (r.vertex_offset as usize) < atlas.vertices.len(),
                "atlas slot {slot} vertex_offset out of bounds"
            );
        }

        // Cherry blossom vertices should remain clearly pink (R > G + 0.15)
        let cherry_slot = tree_kind_index(ProcTreeKind::Cherry) * TREE_LOD_COUNT;
        let cr = atlas.ranges[cherry_slot];
        let next_v_end = atlas.ranges[cherry_slot + 1].vertex_offset as usize;
        let cherry_verts = &atlas.vertices[(cr.vertex_offset as usize)..next_v_end];
        let has_pink_blossom = cherry_verts
            .iter()
            .any(|v| v.color_tint[3] > 0.5 && v.color_tint[0] > v.color_tint[1] + 0.15);
        assert!(has_pink_blossom, "Cherry tree atlas lacks pink blossom vertices");
    }

    #[test]
    fn test_stamp_procedural_tree_new_species() {
        let vox_m = TREE_LOD_VOXEL_M[0];
        for &(kind, expected_leaf) in &[
            (ProcTreeKind::Palm, material::LEAVES),
            (ProcTreeKind::Cherry, material::CHERRY_LEAVES),
            (ProcTreeKind::Redwood, material::LEAVES),
        ] {
            let skel = build_tree_skeleton(kind, 42_000, vox_m);
            let mut trunk_chunk = PaddedChunk::new_empty();
            stamp_procedural_tree(&mut trunk_chunk, &skel, 2.0, 0.0, 2.0, 0.0, 0.0, 0.0, vox_m, 77, false);
            let mut found_trunk = false;
            for z in 1..(PADDED_SIZE - 1) {
                for y in 1..(PADDED_SIZE - 1) {
                    for x in 1..(PADDED_SIZE - 1) {
                        if trunk_chunk.get(x, y, z) == skel.trunk_mat {
                            found_trunk = true;
                        }
                    }
                }
            }
            assert!(found_trunk, "{kind:?} trunk not stamped");

            // Stamp crown region centered on a guaranteed leaf shelf
            let shelf_c = skel.leaf_shelves[0].center;
            let mut crown_chunk = PaddedChunk::new_empty();
            stamp_procedural_tree(
                &mut crown_chunk,
                &skel,
                2.0,
                0.0,
                2.0,
                shelf_c.x,
                (shelf_c.y - 2.0).max(0.5),
                shelf_c.z,
                vox_m,
                77,
                false,
            );
            let mut found_leaf = false;
            for z in 1..(PADDED_SIZE - 1) {
                for y in 1..(PADDED_SIZE - 1) {
                    for x in 1..(PADDED_SIZE - 1) {
                        if crown_chunk.get(x, y, z) == expected_leaf {
                            found_leaf = true;
                        }
                    }
                }
            }
            assert!(found_leaf, "{kind:?} crown leaves ({expected_leaf}) not stamped");
        }
    }
