// Lean compiler output
// Module: Substrate.Collapse
// Imports: public import Init public meta import Init public import Substrate.CollapseCore public import Mathlib.Algebra.BigOperators.Fin public import Mathlib.Algebra.Quaternion public import Mathlib.Analysis.Calculus.Deriv.Inv public import Mathlib.Analysis.Calculus.Deriv.Mul public import Mathlib.Analysis.Calculus.Deriv.Pow public import Mathlib.Analysis.SpecialFunctions.Log.Basic public import Mathlib.Analysis.SpecialFunctions.Pow.Real public import Mathlib.Analysis.SpecialFunctions.Sqrt public import Mathlib.Analysis.SpecialFunctions.Trigonometric.Basic public import Mathlib.Data.Complex.Basic public import Mathlib.Data.List.Basic public import Mathlib.Data.Matrix.Mul public import Mathlib.Data.NNReal.Basic public import Mathlib.Data.Real.Basic public import Mathlib.Data.ZMod.Basic public import Mathlib.LinearAlgebra.Dimension.Constructions public import Mathlib.LinearAlgebra.Matrix.Notation public import Mathlib.Order.Interval.Finset.Nat public import Mathlib.Tactic.Abel public import Mathlib.Tactic.Bound public import Mathlib.Tactic.Common public import Mathlib.Tactic.FieldSimp public import Mathlib.Tactic.FinCases public import Mathlib.Tactic.GCongr public import Mathlib.Tactic.Group public import Mathlib.Tactic.IntervalCases public import Mathlib.Tactic.Linarith public import Mathlib.Tactic.LinearCombination public import Mathlib.Tactic.Module public import Mathlib.Tactic.NormNum public import Mathlib.Tactic.Positivity public import Mathlib.Tactic.Ring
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
lean_object* lp_mathlib_AddMonoid_toAddZeroClass___redArg(lean_object*);
lean_object* l_List_mapTR_loop___redArg(lean_object*, lean_object*, lean_object*);
lean_object* l_List_sum___redArg(lean_object*, lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_foldKey___redArg(lean_object*, lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_foldKey(lean_object*, lean_object*, lean_object*, lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_List_foldl___at___00Sanguine_Collapse_streamFold_spec__0___redArg(lean_object*, lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_streamFold___redArg(lean_object*, lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_streamFold(lean_object*, lean_object*, lean_object*, lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_List_foldl___at___00Sanguine_Collapse_streamFold_spec__0(lean_object*, lean_object*, lean_object*, lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_foldKey___redArg(lean_object* v_inst_1_, lean_object* v_c_2_, lean_object* v_xs_3_){
_start:
{
lean_object* v_toAddSemigroup_4_; lean_object* v___x_5_; lean_object* v_toZero_6_; lean_object* v___x_7_; lean_object* v___x_8_; lean_object* v___x_9_; 
v_toAddSemigroup_4_ = lean_ctor_get(v_inst_1_, 0);
lean_inc(v_toAddSemigroup_4_);
v___x_5_ = lp_mathlib_AddMonoid_toAddZeroClass___redArg(v_inst_1_);
lean_dec_ref(v_inst_1_);
v_toZero_6_ = lean_ctor_get(v___x_5_, 0);
lean_inc(v_toZero_6_);
lean_dec_ref(v___x_5_);
v___x_7_ = lean_box(0);
v___x_8_ = l_List_mapTR_loop___redArg(v_c_2_, v_xs_3_, v___x_7_);
v___x_9_ = l_List_sum___redArg(v_toAddSemigroup_4_, v_toZero_6_, v___x_8_);
lean_dec(v_toZero_6_);
return v___x_9_;
}
}
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_foldKey(lean_object* v_00_u03b4_10_, lean_object* v_00_u03ba_11_, lean_object* v_inst_12_, lean_object* v_c_13_, lean_object* v_xs_14_){
_start:
{
lean_object* v___x_15_; 
v___x_15_ = lp_sanguine_x2dproof_Sanguine_Collapse_foldKey___redArg(v_inst_12_, v_c_13_, v_xs_14_);
return v___x_15_;
}
}
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_List_foldl___at___00Sanguine_Collapse_streamFold_spec__0___redArg(lean_object* v_f_16_, lean_object* v_x_17_, lean_object* v_x_18_){
_start:
{
if (lean_obj_tag(v_x_18_) == 0)
{
lean_dec(v_f_16_);
return v_x_17_;
}
else
{
lean_object* v_head_19_; lean_object* v_tail_20_; lean_object* v___x_21_; 
v_head_19_ = lean_ctor_get(v_x_18_, 0);
lean_inc(v_head_19_);
v_tail_20_ = lean_ctor_get(v_x_18_, 1);
lean_inc(v_tail_20_);
lean_dec_ref(v_x_18_);
lean_inc(v_f_16_);
v___x_21_ = lean_apply_2(v_f_16_, v_x_17_, v_head_19_);
v_x_17_ = v___x_21_;
v_x_18_ = v_tail_20_;
goto _start;
}
}
}
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_streamFold___redArg(lean_object* v_f_23_, lean_object* v_init_24_, lean_object* v_xs_25_){
_start:
{
lean_object* v___x_26_; 
v___x_26_ = lp_sanguine_x2dproof_List_foldl___at___00Sanguine_Collapse_streamFold_spec__0___redArg(v_f_23_, v_init_24_, v_xs_25_);
return v___x_26_;
}
}
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_Sanguine_Collapse_streamFold(lean_object* v_00_u03c3_27_, lean_object* v_00_u03b1_28_, lean_object* v_f_29_, lean_object* v_init_30_, lean_object* v_xs_31_){
_start:
{
lean_object* v___x_32_; 
v___x_32_ = lp_sanguine_x2dproof_List_foldl___at___00Sanguine_Collapse_streamFold_spec__0___redArg(v_f_29_, v_init_30_, v_xs_31_);
return v___x_32_;
}
}
LEAN_EXPORT lean_object* lp_sanguine_x2dproof_List_foldl___at___00Sanguine_Collapse_streamFold_spec__0(lean_object* v_00_u03c3_33_, lean_object* v_00_u03b1_34_, lean_object* v_f_35_, lean_object* v_x_36_, lean_object* v_x_37_){
_start:
{
lean_object* v___x_38_; 
v___x_38_ = lp_sanguine_x2dproof_List_foldl___at___00Sanguine_Collapse_streamFold_spec__0___redArg(v_f_35_, v_x_36_, v_x_37_);
return v___x_38_;
}
}
lean_object* initialize_Init(uint8_t builtin);
lean_object* initialize_Init(uint8_t builtin);
lean_object* initialize_sanguine_x2dproof_Substrate_CollapseCore(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Algebra_BigOperators_Fin(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Algebra_Quaternion(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Analysis_Calculus_Deriv_Inv(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Analysis_Calculus_Deriv_Mul(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Analysis_Calculus_Deriv_Pow(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Analysis_SpecialFunctions_Log_Basic(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Analysis_SpecialFunctions_Pow_Real(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Analysis_SpecialFunctions_Sqrt(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Analysis_SpecialFunctions_Trigonometric_Basic(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Data_Complex_Basic(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Data_List_Basic(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Data_Matrix_Mul(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Data_NNReal_Basic(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Data_Real_Basic(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Data_ZMod_Basic(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_LinearAlgebra_Dimension_Constructions(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_LinearAlgebra_Matrix_Notation(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Order_Interval_Finset_Nat(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Tactic_Abel(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Tactic_Bound(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Tactic_Common(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Tactic_FieldSimp(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Tactic_FinCases(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Tactic_GCongr(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Tactic_Group(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Tactic_IntervalCases(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Tactic_Linarith(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Tactic_LinearCombination(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Tactic_Module(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Tactic_NormNum(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Tactic_Positivity(uint8_t builtin);
lean_object* initialize_mathlib_Mathlib_Tactic_Ring(uint8_t builtin);
static bool _G_initialized = false;
LEAN_EXPORT lean_object* initialize_sanguine_x2dproof_Substrate_Collapse(uint8_t builtin) {
lean_object * res;
if (_G_initialized) return lean_io_result_mk_ok(lean_box(0));
_G_initialized = true;
res = initialize_Init(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_Init(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_sanguine_x2dproof_Substrate_CollapseCore(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Algebra_BigOperators_Fin(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Algebra_Quaternion(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Analysis_Calculus_Deriv_Inv(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Analysis_Calculus_Deriv_Mul(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Analysis_Calculus_Deriv_Pow(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Analysis_SpecialFunctions_Log_Basic(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Analysis_SpecialFunctions_Pow_Real(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Analysis_SpecialFunctions_Sqrt(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Analysis_SpecialFunctions_Trigonometric_Basic(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Data_Complex_Basic(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Data_List_Basic(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Data_Matrix_Mul(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Data_NNReal_Basic(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Data_Real_Basic(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Data_ZMod_Basic(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_LinearAlgebra_Dimension_Constructions(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_LinearAlgebra_Matrix_Notation(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Order_Interval_Finset_Nat(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Tactic_Abel(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Tactic_Bound(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Tactic_Common(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Tactic_FieldSimp(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Tactic_FinCases(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Tactic_GCongr(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Tactic_Group(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Tactic_IntervalCases(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Tactic_Linarith(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Tactic_LinearCombination(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Tactic_Module(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Tactic_NormNum(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Tactic_Positivity(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_mathlib_Mathlib_Tactic_Ring(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
return lean_io_result_mk_ok(lean_box(0));
}
#ifdef __cplusplus
}
#endif
