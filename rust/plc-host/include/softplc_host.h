#ifndef SOFTPLC_HOST_H
#define SOFTPLC_HOST_H
#include <stdint.h>
#ifdef _WIN32
#define SPL_CALL __cdecl
#ifdef SOFTPLC_STATIC_DECL
#define SPL_API
#else
#define SPL_API __declspec(dllimport)
#endif
#else
#define SPL_CALL
#define SPL_API
#endif
#ifdef __cplusplus
extern "C" {
#endif
#define SOFTPLC_ABI_VERSION 0x00010000u
typedef uint64_t softplc_handle;
enum { SPL_OK=0, SPL_NOT_DUE=1, SPL_BUFFER_TOO_SMALL=2, SPL_INVALID=-1, SPL_RUNTIME=-2, SPL_PANIC=-3 };
enum { SPL_STOP=0, SPL_RUN=1, SPL_FAULT=2 };
/* Input strings are UTF-8 bytes with explicit length, excluding NUL.
 * Output strings use caller-owned byte arrays. needed includes trailing NUL.
 * A NULL buffer with capacity 0 queries required size (returns 2).
 * All pointers must be valid for their declared sizes and must not overlap.
 * No ownership is transferred. Handles are not pointers. */
SPL_API uint32_t SPL_CALL softplc_abi_version(void);
SPL_API int32_t SPL_CALL softplc_create(const uint8_t *path,uint32_t len,softplc_handle *out);
SPL_API int32_t SPL_CALL softplc_create_connected(const uint8_t *path,uint32_t len,const uint8_t *config,uint32_t config_len,uint32_t allow_external,softplc_handle *out);
SPL_API int32_t SPL_CALL softplc_destroy(softplc_handle h);
SPL_API int32_t SPL_CALL softplc_start(softplc_handle h);
SPL_API int32_t SPL_CALL softplc_stop(softplc_handle h);
SPL_API int32_t SPL_CALL softplc_reset(softplc_handle h);
SPL_API int32_t SPL_CALL softplc_step(softplc_handle h);
SPL_API int32_t SPL_CALL softplc_scan(softplc_handle h);
SPL_API int32_t SPL_CALL softplc_state(softplc_handle h,uint32_t *out);
SPL_API int32_t SPL_CALL softplc_read_i64(softplc_handle h,const uint8_t *name,uint32_t len,int64_t *out);
SPL_API int32_t SPL_CALL softplc_write_i64(softplc_handle h,const uint8_t *name,uint32_t len,int64_t value);
SPL_API int32_t SPL_CALL softplc_read_f64(softplc_handle h,const uint8_t *name,uint32_t len,double *out);
SPL_API int32_t SPL_CALL softplc_write_f64(softplc_handle h,const uint8_t *name,uint32_t len,double value);
SPL_API int32_t SPL_CALL softplc_read_json(softplc_handle h,const uint8_t *name,uint32_t len,uint8_t *buf,uint32_t cap,uint32_t *needed);
SPL_API int32_t SPL_CALL softplc_write_json(softplc_handle h,const uint8_t *name,uint32_t len,const uint8_t *value,uint32_t value_len);
SPL_API int32_t SPL_CALL softplc_write_batch_json(softplc_handle h,const uint8_t *buf,uint32_t len);
SPL_API int32_t SPL_CALL softplc_snapshot_json(softplc_handle h,uint8_t *buf,uint32_t cap,uint32_t *needed);
SPL_API int32_t SPL_CALL softplc_diagnostics_json(softplc_handle h,uint8_t *buf,uint32_t cap,uint32_t *needed);
SPL_API int32_t SPL_CALL softplc_last_error(uint8_t *buf,uint32_t cap,uint32_t *needed);
#ifdef __cplusplus
}
#endif
#endif
