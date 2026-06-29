#pragma once
#ifdef __cplusplus
extern "C" {
#endif
void song_init(const char* layout_path, const char* blob_path, int n_threads);
int  song_prime(const int* token_ids, int n);  /* returns first generated token (argmax of logits after last prime step) */
int  song_decode_one(int tok, int pos, int vocab_size, double* logits_out);
void song_free(void);
#ifdef __cplusplus
}
#endif
