//go:build android

#include <jni.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>

extern char* GoCallJson(char* method, char* payload);
extern void* GoReadHandleBytes(int64_t handleID, int64_t offset, int32_t length, int32_t* outLen);
extern void GoFree(void* ptr);

// Text goes through byte arrays with real UTF-8. The string functions of JNI use a variant of it
// that writes an emoji in a file name in another way, and may end the app when they read one.
static char* copy_text(JNIEnv* env, jbyteArray bytes) {
    if (bytes == NULL) {
        return NULL;
    }
    jsize length = (*env)->GetArrayLength(env, bytes);
    char* text = malloc((size_t)length + 1);
    if (text != NULL) {
        (*env)->GetByteArrayRegion(env, bytes, 0, length, (jbyte*)text);
        text[length] = '\0';
    }
    return text;
}

// Returns NULL when there is not enough memory.
JNIEXPORT jbyteArray JNICALL
Java_com_mobilerclone_rclone_RcloneNative_callJsonBytes(
    JNIEnv* env,
    jobject thiz,
    jbyteArray jMethod,
    jbyteArray jPayload
) {
    (void)thiz;
    char* method = copy_text(env, jMethod);
    char* payload = copy_text(env, jPayload);
    char* result = NULL;
    if (method != NULL && payload != NULL) {
        result = GoCallJson(method, payload);
    }
    free(method);
    free(payload);
    if (result == NULL) {
        return NULL;
    }
    size_t length = strlen(result);
    jbyteArray out = NULL;
    if (length <= INT32_MAX) {
        out = (*env)->NewByteArray(env, (jsize)length);
    }
    if (out != NULL) {
        (*env)->SetByteArrayRegion(env, out, 0, (jsize)length, (const jbyte*)result);
    }
    GoFree(result);
    return out;
}

JNIEXPORT jbyteArray JNICALL
Java_com_mobilerclone_rclone_RcloneNative_readHandleBytes(
    JNIEnv* env,
    jobject thiz,
    jlong handleId,
    jlong offset,
    jint length
) {
    (void)thiz;
    int32_t outLen = 0;
    void* buf = GoReadHandleBytes((int64_t)handleId, (int64_t)offset, (int32_t)length, &outLen);
    if (outLen < 0) {
        if (buf != NULL) {
            GoFree(buf);
        }
        return NULL;
    }
    jbyteArray arr = (*env)->NewByteArray(env, (jsize)outLen);
    if (arr != NULL && outLen > 0 && buf != NULL) {
        (*env)->SetByteArrayRegion(env, arr, 0, (jsize)outLen, (const jbyte*)buf);
    }
    if (buf != NULL) {
        GoFree(buf);
    }
    return arr;
}
