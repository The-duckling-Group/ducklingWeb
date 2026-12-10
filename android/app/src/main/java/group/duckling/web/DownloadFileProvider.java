package group.duckling.web;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.Environment;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import android.util.Base64;
import android.webkit.MimeTypeMap;

import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.nio.charset.StandardCharsets;

/**
 * Pure Android SDK ContentProvider (zero AndroidX dependency) that safely exposes downloaded files
 * inside app storage via content://group.duckling.web.files/... with temporary read permissions.
 */
public final class DownloadFileProvider extends ContentProvider {
    public static final String AUTHORITY = "group.duckling.web.files";

    public static Uri uriForFile(File file) {
        String encoded = Base64.encodeToString(
                file.getAbsolutePath().getBytes(StandardCharsets.UTF_8),
                Base64.URL_SAFE | Base64.NO_WRAP
        );
        return new Uri.Builder()
                .scheme("content")
                .authority(AUTHORITY)
                .appendPath(encoded)
                .appendPath(file.getName())
                .build();
    }

    public static String guessMimeType(File file) {
        String name = file.getName();
        int dot = name.lastIndexOf('.');
        if (dot >= 0 && dot + 1 < name.length()) {
            String ext = name.substring(dot + 1).toLowerCase();
            String mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext);
            if (mime != null && !mime.isEmpty()) {
                return mime;
            }
            if ("apk".equals(ext)) {
                return "application/vnd.android.package-archive";
            }
        }
        return "application/octet-stream";
    }

    private File resolveSafeFile(Uri uri) throws FileNotFoundException {
        Context ctx = getContext();
        if (ctx == null || uri == null || uri.getPathSegments().isEmpty()) {
            throw new FileNotFoundException("Invalid URI");
        }
        String token = uri.getPathSegments().get(0);
        byte[] decoded = Base64.decode(token, Base64.URL_SAFE);
        File target = new File(new String(decoded, StandardCharsets.UTF_8));
        try {
            File canonTarget = target.getCanonicalFile();
            File filesRoot = ctx.getFilesDir().getCanonicalFile();
            File extDlRoot = ctx.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS);
            boolean allowed = canonTarget.getPath().startsWith(filesRoot.getPath() + File.separator);
            if (!allowed && extDlRoot != null) {
                String canonExt = extDlRoot.getCanonicalFile().getPath();
                allowed = canonTarget.getPath().startsWith(canonExt + File.separator)
                        || canonTarget.getPath().equals(canonExt);
            }
            if (!allowed || !canonTarget.isFile()) {
                throw new FileNotFoundException("Access denied");
            }
            return canonTarget;
        } catch (IOException e) {
            throw new FileNotFoundException("Invalid path");
        }
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public Cursor query(Uri uri, String[] projection, String selection, String[] selectionArgs, String sortOrder) {
        File file;
        try {
            file = resolveSafeFile(uri);
        } catch (FileNotFoundException e) {
            return null;
        }
        String[] cols = projection != null
                ? projection
                : new String[]{OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
        String[] outCols = new String[cols.length];
        Object[] outVals = new Object[cols.length];
        int n = 0;
        for (String col : cols) {
            if (OpenableColumns.DISPLAY_NAME.equals(col)) {
                outCols[n] = OpenableColumns.DISPLAY_NAME;
                outVals[n++] = file.getName();
            } else if (OpenableColumns.SIZE.equals(col)) {
                outCols[n] = OpenableColumns.SIZE;
                outVals[n++] = file.length();
            }
        }
        String[] finalCols = new String[n];
        Object[] finalVals = new Object[n];
        System.arraycopy(outCols, 0, finalCols, 0, n);
        System.arraycopy(outVals, 0, finalVals, 0, n);

        MatrixCursor cursor = new MatrixCursor(finalCols, 1);
        cursor.addRow(finalVals);
        return cursor;
    }

    @Override
    public String getType(Uri uri) {
        try {
            return guessMimeType(resolveSafeFile(uri));
        } catch (FileNotFoundException e) {
            return "application/octet-stream";
        }
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        File file = resolveSafeFile(uri);
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        throw new UnsupportedOperationException("Read-only provider");
    }

    @Override
    public int delete(Uri uri, String selection, String[] selectionArgs) {
        throw new UnsupportedOperationException("Read-only provider");
    }

    @Override
    public int update(Uri uri, ContentValues values, String selection, String[] selectionArgs) {
        throw new UnsupportedOperationException("Read-only provider");
    }
}
