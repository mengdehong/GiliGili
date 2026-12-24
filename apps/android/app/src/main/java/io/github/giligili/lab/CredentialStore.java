package io.github.giligili.lab;

import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;
import java.nio.charset.StandardCharsets;
import java.security.KeyStore;
import java.util.Arrays;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

public final class CredentialStore {
    private static final String ALIAS = "io.github.giligili.lab.credentials.v1";
    private static final String PREFIX = "g1:";
    private static final int MAX_BYTES = 32768;

    private CredentialStore() {}

    public static boolean initialize() {
        try {
            install();
            return true;
        } catch (Exception | LinkageError ignored) {
            return false;
        }
    }

    private static native void install();

    private static synchronized SecretKey key(String alias, boolean create) throws Exception {
        KeyStore store = KeyStore.getInstance("AndroidKeyStore");
        store.load(null);
        if (store.containsAlias(alias)) {
            java.security.Key saved = store.getKey(alias, null);
            if (!(saved instanceof SecretKey)) throw new IllegalStateException();
            return (SecretKey) saved;
        }
        if (!create) throw new IllegalStateException();
        KeyGenerator generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
        generator.init(new KeyGenParameterSpec.Builder(alias,
                KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                .setKeySize(256)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setRandomizedEncryptionRequired(true)
                .build());
        return generator.generateKey();
    }

    private static byte[] aad(String mid, String field) {
        if (mid == null || mid.length() == 0 || mid.length() > 20
                || mid.charAt(0) == '0' || !mid.chars().allMatch(c -> c >= '0' && c <= '9')
                || !("cookie".equals(field) || "access_key".equals(field))) {
            throw new IllegalArgumentException();
        }
        return ("io.github.giligili.lab|credentials|g1|" + mid + "|" + field)
                .getBytes(StandardCharsets.UTF_8);
    }

    public static String encrypt(String mid, String field, String value) {
        return encryptWithAlias(ALIAS, mid, field, value);
    }

    static String encryptWithAlias(String alias, String mid, String field, String value) {
        byte[] plain = null;
        try {
            byte[] aad = aad(mid, field);
            if (value == null || value.length() > MAX_BYTES) throw new IllegalArgumentException();
            plain = value.getBytes(StandardCharsets.UTF_8);
            if (plain.length > MAX_BYTES) throw new IllegalArgumentException();
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.ENCRYPT_MODE, key(alias, true));
            byte[] iv = cipher.getIV();
            if (iv == null || iv.length != 12) throw new IllegalStateException();
            cipher.updateAAD(aad);
            byte[] encrypted = cipher.doFinal(plain);
            if (encrypted.length != plain.length + 16) throw new IllegalStateException();
            byte[] envelope = new byte[iv.length + encrypted.length];
            System.arraycopy(iv, 0, envelope, 0, iv.length);
            System.arraycopy(encrypted, 0, envelope, iv.length, encrypted.length);
            return PREFIX + Base64.encodeToString(envelope, Base64.NO_WRAP);
        } catch (Exception ignored) {
            throw new IllegalStateException("Credential protection failed");
        } finally {
            if (plain != null) Arrays.fill(plain, (byte) 0);
        }
    }

    public static String decrypt(String mid, String field, String value) {
        return decryptWithAlias(ALIAS, mid, field, value);
    }

    static String decryptWithAlias(String alias, String mid, String field, String value) {
        byte[] plain = null;
        try {
            byte[] aad = aad(mid, field);
            if (value == null || !value.startsWith(PREFIX) || value.length() > 50000) throw new IllegalArgumentException();
            String encoded = value.substring(PREFIX.length());
            byte[] envelope = Base64.decode(encoded, Base64.NO_WRAP);
            if (envelope.length < 28 || envelope.length > MAX_BYTES + 28
                    || !Base64.encodeToString(envelope, Base64.NO_WRAP).equals(encoded)) throw new IllegalArgumentException();
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.DECRYPT_MODE, key(alias, false), new GCMParameterSpec(128, envelope, 0, 12));
            cipher.updateAAD(aad);
            plain = cipher.doFinal(envelope, 12, envelope.length - 12);
            return new String(plain, StandardCharsets.UTF_8);
        } catch (Exception ignored) {
            throw new IllegalStateException("Credential protection failed");
        } finally {
            if (plain != null) Arrays.fill(plain, (byte) 0);
        }
    }
}
