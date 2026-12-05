// Data table specimen: `?theme=light&page=table`, built from the app's own
// data-table pieces the way the game log is. The native gallery draws the
// same table (`kit-gallery -- --page table`).
import { useState } from 'react';

import type { AppColumnDef } from '@/components/data-table/appTable';
import { useAppTable } from '@/components/data-table/appTable';
import { DataTableSortButton } from '@/components/data-table/DataTableSortButton';
import {
    DATA_TABLE_METADATA_CELL_CLASS_NAME,
    DATA_TABLE_PRIMARY_CELL_CLASS_NAME,
    DataTableColumnSizeColGroup,
    DataTableHeader,
    DataTablePagination,
    DataTableRow,
    DataTableScrollArea,
    DataTableSurface,
    getDataTableSizingStyle
} from '@/components/data-table/DataTableView';
import { ResizableTableCell } from '@/components/data-table/ResizableTableParts';
import { Table, TableBody } from '@/ui/shadcn/table';

export type LogRow = {
    id: number;
    date: string;
    type: string;
    name: string;
    detail: string;
};

const NAMES = ['Ayla', 'Bram', 'Cyra', 'Dax', 'Eli', 'Fen', 'Gus', 'Hana'];
const TYPES = ['Joined', 'Left', 'Location', 'Avatar change'];
const WORLDS = ['The Great Pug', 'Midnight Rooftop', 'Black Cat', 'Home'];

/** 30 rows, the same in the native gallery (`table_rows`). */
export const LOG_ROWS: LogRow[] = Array.from({ length: 30 }, (_, i) => ({
    id: i,
    date: `12/05 ${String(23 - Math.floor(i / 2)).padStart(2, '0')}:${String((i * 7) % 60).padStart(2, '0')}`,
    type: TYPES[i % TYPES.length],
    name: NAMES[(i * 3) % NAMES.length],
    detail: WORLDS[(i * 5) % WORLDS.length]
}));

const COLUMNS: AppColumnDef<LogRow>[] = [
    {
        id: 'date',
        accessorKey: 'date',
        size: 120,
        meta: {
            label: 'Date',
            tableCellClassName: DATA_TABLE_METADATA_CELL_CLASS_NAME
        },
        header: ({ column }) => (
            <DataTableSortButton column={column} label="Date" />
        )
    },
    {
        id: 'type',
        accessorKey: 'type',
        size: 110,
        meta: { label: 'Type' },
        header: ({ column }) => (
            <DataTableSortButton column={column} label="Type" />
        )
    },
    {
        id: 'name',
        accessorKey: 'name',
        size: 100,
        meta: {
            label: 'Name',
            tableCellClassName: DATA_TABLE_PRIMARY_CELL_CLASS_NAME
        },
        header: ({ column }) => (
            <DataTableSortButton column={column} label="Name" />
        )
    },
    {
        id: 'detail',
        accessorKey: 'detail',
        size: 150,
        minSize: 120,
        meta: { label: 'Detail' },
        enableSorting: false,
        header: 'Detail'
    }
];

export function TableSpecimen() {
    const [pagination, setPagination] = useState({
        pageIndex: 0,
        pageSize: 10
    });
    const [sorting, setSorting] = useState([{ id: 'date', desc: true }]);
    const table = useAppTable<LogRow>({
        columns: COLUMNS,
        data: LOG_ROWS,
        state: { pagination, sorting },
        onPaginationChange: setPagination,
        onSortingChange: setSorting,
        enableColumnResizing: true,
        columnResizeMode: 'onChange'
    });
    return (
        <div className="flex h-[600px] flex-col gap-3">
            <DataTableSurface>
                <DataTableScrollArea>
                    <Table
                        className="table-fixed"
                        style={getDataTableSizingStyle(table)}
                    >
                        <DataTableColumnSizeColGroup table={table} />
                        <DataTableHeader table={table} />
                        <TableBody>
                            {table.getRowModel().rows.map((row) => (
                                <DataTableRow key={row.id}>
                                    {row.getVisibleCells().map((cell) => (
                                        <ResizableTableCell
                                            key={cell.id}
                                            cell={cell}
                                        />
                                    ))}
                                </DataTableRow>
                            ))}
                        </TableBody>
                    </Table>
                </DataTableScrollArea>
            </DataTableSurface>
            <DataTablePagination
                table={table}
                pageIndex={pagination.pageIndex}
                pageCount={table.getPageCount()}
                pageSize={pagination.pageSize}
                pageSizes={[10, 25, 50]}
                pageSizeLabel="Rows per page"
                previousLabel="Previous"
                nextLabel="Next"
                onPageSizeChange={(value) =>
                    setPagination({ pageIndex: 0, pageSize: Number(value) })
                }
            />
        </div>
    );
}
