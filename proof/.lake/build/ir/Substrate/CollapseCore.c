// Lean compiler output
// Module: Substrate.CollapseCore
// Imports: public import Init public meta import Init public import Std.Data.HashMap
#include <lean/lean.h>
#if defined(__clang__)
#pragma clang diagnostic ignored "-Wunused-parameter"
#pragma clang diagnostic ignored "-Wunused-label"
#elif defined(__GNUC__) && !defined(__CLANG__)
#pragma GCC diagnostic ignored "-Wunused-parameter"
#pragma GCC diagnostic ignored "-Wunused-label"
#pragma GCC diagnostic ignored "-Wunused-but-set-variable"
#endif
#ifdef __cplusplus
extern "C" {
#endif
lean_object* l_Std_DHashMap_Internal_Raw_u2080_insert___redArg(lean_object*, lean_object*, lean_object*, lean_object*, lean_object*);
lean_object* lean_mk_array(lean_object*, lean_object*);
lean_object* l_List_foldl___redArg(lean_object*, lean_object*, lean_object*);
lean_object* l_List_lengthTR___redArg(lean_object*);
LEAN_EXPORT uint8_t lp_sanguine_x2dproof_Sanguine_Collapse_Seed_seedEq___redArg(lean_object*, lean_object*, lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_Seed_seedEq___redArg___boxed(lean_object*, lean_object*, lean_object*, lean_object*);
LEAN_EXPORT uint8_t lp_sanguine_x2dproof_Sanguine_Collapse_Seed_seedEq(lean_object*, lean_object*, lean_object*, lean_object*, lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_Seed_seedEq___boxed(lean_object*, lean_object*, lean_object*, lean_object*, lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___redArg___lam__0(lean_object*, lean_object*, lean_object*, lean_object*, lean_object*);
static lean_once_cell_t lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___redArg___closed__0_once = LEAN_ONCE_CELL_INITIALIZER;
static lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___redArg___closed__0;
static lean_once_cell_t lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___redArg___closed__1_once = LEAN_ONCE_CELL_INITIALIZER;
static lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___redArg___closed__1;
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___redArg(lean_object*, lean_object*, lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure(lean_object*, lean_object*, lean_object*, lean_object*, lean_object*, lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___boxed(lean_object*, lean_object*, lean_object*, lean_object*, lean_object*, lean_object*, lean_object*);
LEAN_EXPORT uint8_t lp_sanguine_x2dproof_Sanguine_Collapse_Seed_seedEq___redArg(lean_object* v_inst_1_, lean_object* v_S_2_, lean_object* v_a_3_, lean_object* v_b_4_){
_start:
{
lean_object* v___x_5_; lean_object* v___x_6_; lean_object* v___x_7_; uint8_t v___x_8_; 
lean_inc(v_S_2_);
v___x_5_ = lean_apply_1(v_S_2_, v_a_3_);
v___x_6_ = lean_apply_1(v_S_2_, v_b_4_);
v___x_7_ = lean_apply_2(v_inst_1_, v___x_5_, v___x_6_);
v___x_8_ = lean_unbox(v___x_7_);
return v___x_8_;
}
}
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_Seed_seedEq___redArg___boxed(lean_object* v_inst_9_, lean_object* v_S_10_, lean_object* v_a_11_, lean_object* v_b_12_){
_start:
{
uint8_t v_res_13_; lean_object* v_r_14_; 
v_res_13_ = lp_sanguine_x2dproof_Sanguine_Collapse_Seed_seedEq___redArg(v_inst_9_, v_S_10_, v_a_11_, v_b_12_);
v_r_14_ = lean_box(v_res_13_);
return v_r_14_;
}
}
LEAN_EXPORT uint8_t lp_sanguine_x2dproof_Sanguine_Collapse_Seed_seedEq(lean_object* v_00_u03b1_15_, lean_object* v_00_u03ba_16_, lean_object* v_inst_17_, lean_object* v_S_18_, lean_object* v_a_19_, lean_object* v_b_20_){
_start:
{
uint8_t v___x_21_; 
v___x_21_ = lp_sanguine_x2dproof_Sanguine_Collapse_Seed_seedEq___redArg(v_inst_17_, v_S_18_, v_a_19_, v_b_20_);
return v___x_21_;
}
}
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_Seed_seedEq___boxed(lean_object* v_00_u03b1_22_, lean_object* v_00_u03ba_23_, lean_object* v_inst_24_, lean_object* v_S_25_, lean_object* v_a_26_, lean_object* v_b_27_){
_start:
{
uint8_t v_res_28_; lean_object* v_r_29_; 
v_res_28_ = lp_sanguine_x2dproof_Sanguine_Collapse_Seed_seedEq(v_00_u03b1_22_, v_00_u03ba_23_, v_inst_24_, v_S_25_, v_a_26_, v_b_27_);
v_r_29_ = lean_box(v_res_28_);
return v_r_29_;
}
}
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___redArg___lam__0(lean_object* v_S_30_, lean_object* v_inst_31_, lean_object* v_inst_32_, lean_object* v_m_33_, lean_object* v_x_34_){
_start:
{
lean_object* v___x_35_; lean_object* v___x_36_; lean_object* v___x_37_; 
v___x_35_ = lean_apply_1(v_S_30_, v_x_34_);
v___x_36_ = lean_box(0);
v___x_37_ = l_Std_DHashMap_Internal_Raw_u2080_insert___redArg(v_inst_31_, v_inst_32_, v_m_33_, v___x_35_, v___x_36_);
return v___x_37_;
}
}
static lean_object* _init_lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___redArg___closed__0(void){
_start:
{
lean_object* v___x_38_; lean_object* v___x_39_; lean_object* v___x_40_; 
v___x_38_ = lean_box(0);
v___x_39_ = lean_unsigned_to_nat(16u);
v___x_40_ = lean_mk_array(v___x_39_, v___x_38_);
return v___x_40_;
}
}
static lean_object* _init_lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___redArg___closed__1(void){
_start:
{
lean_object* v___x_41_; lean_object* v___x_42_; lean_object* v___x_43_; 
v___x_41_ = lean_obj_once(&lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___redArg___closed__0, &lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___redArg___closed__0_once, _init_lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___redArg___closed__0);
v___x_42_ = lean_unsigned_to_nat(0u);
v___x_43_ = lean_alloc_ctor(0, 2, 0);
lean_ctor_set(v___x_43_, 0, v___x_42_);
lean_ctor_set(v___x_43_, 1, v___x_41_);
return v___x_43_;
}
}
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___redArg(lean_object* v_inst_44_, lean_object* v_inst_45_, lean_object* v_S_46_, lean_object* v_xs_47_){
_start:
{
lean_object* v___f_48_; lean_object* v___x_49_; lean_object* v_seeds_50_; lean_object* v_size_51_; lean_object* v___x_53_; uint8_t v_isShared_54_; uint8_t v_isSharedCheck_59_; 
v___f_48_ = lean_alloc_closure((void*)(lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___redArg___lam__0), 5, 3);
lean_closure_set(v___f_48_, 0, v_S_46_);
lean_closure_set(v___f_48_, 1, v_inst_44_);
lean_closure_set(v___f_48_, 2, v_inst_45_);
v___x_49_ = lean_obj_once(&lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___redArg___closed__1, &lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___redArg___closed__1_once, _init_lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___redArg___closed__1);
lean_inc(v_xs_47_);
v_seeds_50_ = l_List_foldl___redArg(v___f_48_, v___x_49_, v_xs_47_);
v_size_51_ = lean_ctor_get(v_seeds_50_, 0);
v_isSharedCheck_59_ = !lean_is_exclusive(v_seeds_50_);
if (v_isSharedCheck_59_ == 0)
{
lean_object* v_unused_60_; 
v_unused_60_ = lean_ctor_get(v_seeds_50_, 1);
lean_dec(v_unused_60_);
v___x_53_ = v_seeds_50_;
v_isShared_54_ = v_isSharedCheck_59_;
goto v_resetjp_52_;
}
else
{
lean_inc(v_size_51_);
lean_dec(v_seeds_50_);
v___x_53_ = lean_box(0);
v_isShared_54_ = v_isSharedCheck_59_;
goto v_resetjp_52_;
}
v_resetjp_52_:
{
lean_object* v___x_55_; lean_object* v___x_57_; 
v___x_55_ = l_List_lengthTR___redArg(v_xs_47_);
lean_dec(v_xs_47_);
if (v_isShared_54_ == 0)
{
lean_ctor_set(v___x_53_, 1, v_size_51_);
lean_ctor_set(v___x_53_, 0, v___x_55_);
v___x_57_ = v___x_53_;
goto v_reusejp_56_;
}
else
{
lean_object* v_reuseFailAlloc_58_; 
v_reuseFailAlloc_58_ = lean_alloc_ctor(0, 2, 0);
lean_ctor_set(v_reuseFailAlloc_58_, 0, v___x_55_);
lean_ctor_set(v_reuseFailAlloc_58_, 1, v_size_51_);
v___x_57_ = v_reuseFailAlloc_58_;
goto v_reusejp_56_;
}
v_reusejp_56_:
{
return v___x_57_;
}
}
}
}
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure(lean_object* v_00_u03b1_61_, lean_object* v_00_u03ba_62_, lean_object* v_inst_63_, lean_object* v_inst_64_, lean_object* v_inst_65_, lean_object* v_S_66_, lean_object* v_xs_67_){
_start:
{
lean_object* v___x_68_; 
v___x_68_ = lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___redArg(v_inst_63_, v_inst_64_, v_S_66_, v_xs_67_);
return v___x_68_;
}
}
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure___boxed(lean_object* v_00_u03b1_69_, lean_object* v_00_u03ba_70_, lean_object* v_inst_71_, lean_object* v_inst_72_, lean_object* v_inst_73_, lean_object* v_S_74_, lean_object* v_xs_75_){
_start:
{
lean_object* v_res_76_; 
v_res_76_ = lp_sanguine_x2dproof_Sanguine_Collapse_Seed_measure(v_00_u03b1_69_, v_00_u03ba_70_, v_inst_71_, v_inst_72_, v_inst_73_, v_S_74_, v_xs_75_);
lean_dec_ref(v_inst_73_);
return v_res_76_;
}
}
lean_object* initialize_Init(uint8_t builtin);
lean_object* initialize_Init(uint8_t builtin);
lean_object* initialize_Std_Data_HashMap(uint8_t builtin);
static bool _G_initialized = false;
LEAN_EXPORT lean_object* initialize_sanguine_x2dproof_Substrate_CollapseCore(uint8_t builtin) {
lean_object * res;
if (_G_initialized) return lean_io_result_mk_ok(lean_box(0));
_G_initialized = true;
res = initialize_Init(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_Init(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_Std_Data_HashMap(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
return lean_io_result_mk_ok(lean_box(0));
}
#ifdef __cplusplus
}
#endif
