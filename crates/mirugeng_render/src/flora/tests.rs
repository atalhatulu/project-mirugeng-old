    use super::*;

    #[test]
    fn test_flora_atlas_species_layout_for_10_trees() {
        assert_eq!(TREE_KIND_COUNT, 10);
        assert_eq!(TREE_ATLAS_SLOTS, 30);
        assert_eq!(SPECIES_PROP_BASE, 45);
        assert_eq!(PROP_SPECIES_COUNT, 14);
        assert_eq!(SPECIES_OBJ_BASE, 59);
        assert_eq!(SPECIES_CREATURE_BASE, 65);
        assert_eq!(SPECIES_VM_BASE, 72);
        assert_eq!(FLORA_SPECIES_COUNT, 82);
    }

    #[test]
    fn test_flora_atlas_loads_starter_vox_models() {
        let (_verts, _idxs, ranges) = build_flora_mesh_atlas();
        for sp in [
            SPECIES_OBJ_LAMP,
            SPECIES_RABBIT,
            SPECIES_FOX,
            SPECIES_VM_AXE,
            SPECIES_VM_PICKAXE,
            SPECIES_VM_LOG,
            SPECIES_VM_RAW_MEAT,
            SPECIES_VM_COOKED_MEAT,
            SPECIES_VM_IRON_ORE,
            SPECIES_VM_IRON_INGOT,
        ] {
            assert!(
                ranges[sp].index_count > 0,
                "tur {sp} icin gecerli .vox mesh uretilmeli"
            );
        }
    }
